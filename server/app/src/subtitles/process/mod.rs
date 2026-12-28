use super::{Task, providers, setting};
use crate::{db, media, resources};
use media_format_core::Subtitle;
use std::{path::Path, process::Stdio};
use subtitle_core::{self as srt, Cue, Work};
use tokio::{
    fs,
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    process::Command,
};

#[cfg(test)]
pub(super) use review::Dialogue;

mod discover;
mod local;
mod publish;
mod resolve;
mod review;
#[cfg(test)]
mod tests;
mod timing;
pub(super) mod translation;

fn tool(name: &str) -> Command {
    let mut cmd = Command::new(name);
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

fn ffmpeg(path: &Path) -> Command {
    let mut cmd = tool("ffmpeg");
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-threads",
        "1",
        "-filter_threads",
        "1",
        "-protocol_whitelist",
        "file",
    ]);
    if let Some(demuxer) = Subtitle::path(path).and_then(Subtitle::demuxer) {
        cmd.args(["-f", demuxer]);
    }
    cmd.arg("-i").arg(path);
    cmd
}

async fn output(mut cmd: Command, limit: u64) -> Work<Vec<u8>> {
    let _guard = resources::background_child(true).await;
    let bad = "媒体解码失败";
    let mut child = cmd.stdout(Stdio::piped()).spawn().map_err(|_| bad)?;
    let mut bytes = Vec::new();
    child
        .stdout
        .take()
        .ok_or(bad)?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| bad)?;
    if bytes.len() as u64 > limit || !child.wait().await.is_ok_and(|s| s.success()) {
        return Err(bad);
    }
    Ok(bytes)
}

pub(super) async fn existing(path: &Path, index: usize) -> Work<Vec<Cue>> {
    let mut cmd = ffmpeg(path);
    cmd.args(["-map", &format!("0:s:{index}"), "-f", "srt", "pipe:1"]);
    srt::parse(&output(cmd, 4 * 1024 * 1024).await?)
}

fn whisper_percent(line: &[u8]) -> Option<u8> {
    let (_, value) = std::str::from_utf8(line)
        .ok()?
        .trim()
        .split_once(": progress =")?;
    let percent = value.trim().strip_suffix('%')?.parse::<u8>().ok()?;
    (1..=100).contains(&percent).then_some(percent)
}

async fn transcribe(pool: &db::Db, task: &Task) -> Work<Vec<Cue>> {
    let path = Path::new(&task.path);
    let model = setting("MYMEDIA_WHISPER_MODEL").ok_or("没有文字字幕，请配置本地 Whisper 模型")?;
    // Avoid decoding up to six hours of audio when the model mount is missing.
    if !fs::metadata(&model)
        .await
        .is_ok_and(|info| info.is_file() && info.len() > 0)
    {
        return Err("本地转写模型不可用，请检查模型路径和挂载");
    }
    let temp = tempfile::tempdir_in(db::data()).map_err(|_| "无法创建转写临时目录")?;
    let wav = temp.path().join("audio.wav");
    let _guard = resources::background_child(true).await;
    if !ffmpeg(path)
        .args([
            "-map",
            "0:a:0",
            "-ac",
            "1",
            "-ar",
            "16000",
            "-t",
            "21600",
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
    let failed = "本地转写失败，请检查 whisper-cli 和模型";
    let mut child = tool("whisper-cli")
        .args(["-m", &model, "-t", "2", "-l", "auto", "-pp", "-osrt", "-of"])
        .arg(temp.path().join("transcript"))
        .arg("-f")
        .arg(wav)
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| failed)?;
    // Consume diagnostics without retaining paths or speech. Keep the frame
    // counter separate: this percentage only describes the transcription step.
    let mut reader = BufReader::new(child.stderr.take().ok_or(failed)?);
    let mut line = Vec::new();
    let mut last = 0;
    loop {
        line.clear();
        if (&mut reader)
            .take(4096)
            .read_until(b'\n', &mut line)
            .await
            .map_err(|_| failed)?
            == 0
        {
            break;
        }
        if let Some(n) = whisper_percent(&line)
            && (n >= last + 5 || (n == 100 && last < n))
        {
            if let Err(super::STALE) = task.stage(pool, &format!("本地音轨转写 {n}%")).await {
                return Err(super::STALE);
            }
            last = n;
        }
    }
    if !child.wait().await.is_ok_and(|s| s.success()) {
        return Err(failed);
    }
    srt::parse(&providers::local(&temp.path().join("transcript.srt")).await?)
}

pub(super) async fn run(pool: &db::Db, t: &Task) -> Work<(String, bool)> {
    if media::hls::manifest(&t.path) {
        return Err("本地 HLS 暂不支持字幕分析");
    }
    if !t.valid() {
        return Err("文件已变化、状态不符或超过 6 小时");
    }
    if t.review {
        return review::review(pool, t).await;
    }
    publish::save(pool, t).await.map(|detail| (detail, false))
}
