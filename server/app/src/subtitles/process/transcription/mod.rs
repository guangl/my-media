//! Five-minute cores with context on each side. Persist only original, local
//! timestamps. Retrying translation must not consume a partially translated track.
use super::{ffmpeg_at, repetition, tool};
use crate::{
    infrastructure::db,
    infrastructure::resources,
    media,
    subtitles::{Task, setting},
};
use std::{path::Path, process::Stdio};
use subtitle_core::{
    Cue, Work, providers,
    transcription::{self, STEP, Segment},
};
use tokio::{
    fs,
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
};

mod checkpoint;
#[cfg(test)]
#[path = "../../../../../tests/app/subtitles/process/transcription/tests.rs"]
mod tests;

const FAILED: &str = "本地转写失败，请检查 whisper-cli 和模型";

fn whisper_percent(line: &[u8]) -> Option<u8> {
    let (_, value) = std::str::from_utf8(line)
        .ok()?
        .trim()
        .split_once(": progress =")?;
    let percent = value.trim().strip_suffix('%')?.parse::<u8>().ok()?;
    (1..=100).contains(&percent).then_some(percent)
}

async fn recognize(
    pool: &db::Db,
    task: &Task,
    model: &str,
    dir: &Path,
    part: Segment,
    reset_context: bool,
) -> Work<Vec<u8>> {
    let temp = tempfile::tempdir_in(dir).map_err(|_| "无法创建转写临时目录")?;
    let wav = temp.path().join("audio.wav");
    let _guard = resources::background_child(true).await;
    if !ffmpeg_at(Path::new(&task.path), part.offset())
        .args([
            "-map",
            "0:a:0",
            "-ac",
            "1",
            "-ar",
            "16000",
            "-t",
            &format!("{}ms", part.length()),
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&wav)
        .status()
        .await
        .is_ok_and(|s| s.success())
    {
        return Err("无法提取转写音轨");
    }
    let mut command = tool("whisper-cli");
    if reset_context {
        command.args(["-mc", "0"]);
    }
    let mut child = command
        .args([
            "-m",
            model,
            "-t",
            &resources::whisper_threads(),
            "-l",
            "auto",
            "-pp",
            "-osrt",
            "-of",
        ])
        .arg(temp.path().join("transcript"))
        .arg("-f")
        .arg(wav)
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| FAILED)?;
    let mut reader = BufReader::new(child.stderr.take().ok_or(FAILED)?);
    let mut line = Vec::new();
    let mut last = part.percent(0);
    loop {
        line.clear();
        if (&mut reader)
            .take(4096)
            .read_until(b'\n', &mut line)
            .await
            .map_err(|_| FAILED)?
            == 0
        {
            break;
        }
        if let Some(n) = whisper_percent(&line) {
            let percent = part.percent(n);
            if percent > last && percent < part.percent(100) {
                task.stage(pool, &format!("本地音轨转写 {percent}%"))
                    .await?;
                last = percent;
            }
        }
    }
    let status = child.wait().await.map_err(|_| FAILED)?;
    if !status.success() {
        tracing::warn!(%status, "whisper-cli exited before writing a transcript");
        return Err(FAILED);
    }
    providers::local(&temp.path().join("transcript.srt")).await
}

// Validate the actual core after assigning the overlapping context. A failed
// attempt must not change even the previous segment's last crossing cue.
fn append_checked(part: Segment, data: &[u8], cues: &mut Vec<Cue>) -> Work<()> {
    let chunk = part.parse_whisper(data)?;
    let before = cues.len();
    let last = cues.last().cloned();
    part.append(cues, chunk);
    let (prefix, incoming) = cues.split_at(before);
    if repetition::detected(prefix, incoming.iter().map(|c| (c, c.text.as_str()))) {
        cues.truncate(before);
        if let Some(last) = last {
            cues[before - 1] = last;
        }
        return Err(repetition::SPEECH);
    }
    Ok(())
}

// A known looping checkpoint goes directly to independent decoding. A new
// loop gets one retry, and neither rejected attempt can become a checkpoint.
async fn checked_segment<F: Future<Output = Work<Vec<u8>>>>(
    part: Segment,
    cues: &mut Vec<Cue>,
    cached: Option<Vec<u8>>,
    mut run: impl FnMut(bool) -> F,
) -> Work<(Vec<u8>, bool)> {
    let mut reset = false;
    if let Some(data) = cached {
        match append_checked(part, &data, cues) {
            Ok(()) => return Ok((data, false)),
            Err(repetition::SPEECH) => reset = true,
            Err(_) => {}
        }
    }
    if !reset {
        let data = run(false).await?;
        match append_checked(part, &data, cues) {
            Ok(()) => return Ok((data, true)),
            Err(repetition::SPEECH) => {}
            Err(reason) => return Err(reason),
        }
    }
    let before = cues.len();
    let data = run(true).await?;
    append_checked(part, &data, cues)?;
    if cues.len() == before {
        return Err(repetition::SPEECH);
    }
    Ok((data, true))
}

async fn model_version(model: &str) -> Work<String> {
    fs::metadata(model)
        .await
        .ok()
        .filter(|m| m.is_file() && m.len() > 0)
        .map(|m| media::version(&m))
        .ok_or("本地转写模型不可用，请检查模型路径和挂载")
}

pub(super) async fn transcribe(pool: &db::Db, task: &Task) -> Work<Vec<Cue>> {
    transcribe_segments(pool, task).await.inspect_err(|reason| {
        tracing::warn!(item_id = %task.item_id, reason, "subtitle transcription did not finish");
    })
}

async fn transcribe_segments(pool: &db::Db, task: &Task) -> Work<Vec<Cue>> {
    let model = setting("MYMEDIA_WHISPER_MODEL").ok_or("没有文字字幕，请配置本地 Whisper 模型")?;
    let version = model_version(&model).await?;
    let key = checkpoint::key(task, &model, &version);
    let dir = checkpoint::open(&db::data(), &key).await?;
    let _ = task.transcription_dir.set(dir.clone());
    let total = (task.duration * 1000.).round() as i64;
    let mut cues = Vec::new();
    let mut bytes = 0;
    for start in (0..total).step_by(STEP as usize) {
        let part = Segment::new(start, total);
        let path = dir.join(format!("{start}.part"));
        let cached = checkpoint::read(&path).await;
        let (model_path, directory) = (model.as_str(), dir.as_path());
        let (data, fresh) = checked_segment(part, &mut cues, cached, |reset| async move {
            let stage = if reset {
                tracing::warn!(item_id = %task.item_id, start, "repeated Whisper output, retrying without text context");
                "转写对白重复，关闭文本上下文重试该分段".to_owned()
            } else {
                format!("本地音轨转写 {}%", part.percent(0))
            };
            task.stage(pool, &stage).await?;
            recognize(pool, task, model_path, directory, part, reset).await
        })
        .await
        .inspect_err(|reason| {
            tracing::warn!(item_id = %task.item_id, start, length = part.length(), reason, "invalid Whisper segment");
        })?;
        bytes += data.len();
        transcription::check_size(bytes, cues.len())?;
        if fresh {
            if model_version(&model).await? != version {
                return Err("转写模型已更换");
            }
            task.stage(pool, "保存转写分段").await?;
            checkpoint::save(path, data).await?;
            task.segment_saved.notify_one();
        }
    }
    task.stage(pool, "本地音轨转写 100%").await?;
    transcription::finish(cues)
}
