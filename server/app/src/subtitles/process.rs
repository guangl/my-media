use super::{Task, opensubtitles, providers, setting};
use crate::{
    db,
    media::{self, sidecars},
    resources,
};
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use media_format_core::Subtitle;
use serde_json::Value;
use std::{io::Write, path::Path, process::Stdio};
use subtitle_core::{self as srt, Cue, Work};
use tokio::{io::AsyncReadExt, process::Command};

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

async fn existing(path: &Path, index: usize) -> Work<Vec<Cue>> {
    let mut cmd = ffmpeg(path);
    cmd.args(["-map", &format!("0:s:{index}"), "-f", "srt", "pipe:1"]);
    srt::parse(&output(cmd, 4 * 1024 * 1024).await?)
}

async fn audio_offset(path: &Path, cues: &[Cue]) -> Work<i64> {
    let mut cmd = ffmpeg(path);
    cmd.args([
        "-map", "0:a:0", "-t", "300", "-ar", "8000", "-ac", "1", "-f", "s16le", "pipe:1",
    ]);
    let pcm = output(cmd, 300 * 16000 + 32768).await?;
    Ok(srt::align(cues, &pcm))
}

async fn transcribe(path: &Path) -> Work<Vec<Cue>> {
    let model = setting("MYMEDIA_WHISPER_MODEL").ok_or("没有文字字幕，请配置本地 Whisper 模型")?;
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
    if !tool("whisper-cli")
        .args(["-m", &model, "-t", "2", "-l", "auto", "-osrt", "-of"])
        .arg(temp.path().join("transcript"))
        .arg("-f")
        .arg(wav)
        .status()
        .await
        .is_ok_and(|s| s.success())
    {
        return Err("本地转写失败，请检查 whisper-cli 和模型");
    }
    srt::parse(&providers::local(&temp.path().join("transcript.srt")).await?)
}

// Original sidecars may already have moved out of the library by the time OCR finishes.
async fn archived(id: &str) -> Option<Vec<Cue>> {
    let root = db::data()
        .canonicalize()
        .ok()?
        .join("shared/subtitles/original");
    let dir = media::captions::managed_dir(&root, id, false)?;
    if dir.canonicalize().ok()? != dir {
        return None;
    }
    let mut files = tokio::fs::read_dir(dir).await.ok()?;
    let mut candidates = Vec::new();
    while let Some(file) = files.next_entry().await.ok()? {
        let path = file.path();
        if file.file_type().await.ok()?.is_file()
            && Subtitle::path(&path).is_some_and(Subtitle::text)
            && media::captions::chinese(&file.file_name().to_string_lossy()) == "no"
        {
            candidates.push(path);
            if candidates.len() >= 32 {
                break;
            }
        }
    }
    candidates.sort();
    for path in candidates {
        if let Ok(cues) = existing(&path, 0).await {
            return Some(cues);
        }
    }
    None
}

fn valid_timing(cues: &[Cue], duration: f64) -> bool {
    !cues.is_empty()
        && cues
            .iter()
            .all(|cue| cue.end <= (duration * 1000.).round() as i64 + 250)
}

async fn local_tracks(t: &Task) -> Work<Option<Vec<Cue>>> {
    let path = Path::new(&t.path);
    let mut tracks = None;
    let managed = media::captions::managed_root(false)
        .and_then(|root| media::captions::managed_dir(&root, &t.file_id, false));
    for sidecar in sidecars::discover(&t.path, &t.file_id).await {
        if !t.valid() {
            return Err("文件已变化");
        }
        let Some(suffix) = sidecar.file_name().and_then(|n| n.to_str()).and_then(|n| {
            if sidecar.parent() == managed.as_deref() {
                Some(n)
            } else {
                n.strip_prefix(path.file_stem()?.to_str()?)
            }
        }) else {
            continue;
        };
        if media::captions::chinese(suffix) != "no"
            || !sidecar.canonicalize().is_ok_and(|p| p == sidecar)
        {
            continue;
        }
        if let Ok(cues) = existing(&sidecar, 0).await
            && valid_timing(&cues, t.duration)
        {
            tracks = Some(cues);
            break;
        }
    }
    if tracks.is_none() {
        tracks = archived(&t.file_id).await;
    }
    if tracks.is_none() {
        let probe = media::probe::inspect(&t.path).await.ok_or("轨道探测失败")?;
        let info: Value = serde_json::from_slice(&probe.stdout).map_err(|_| "轨道信息异常")?;
        for (index, stream) in info["streams"]
            .as_array()
            .ok_or("轨道信息异常")?
            .iter()
            .filter(|s| s["codec_type"] == "subtitle")
            .enumerate()
            .take(32)
        {
            if stream["codec_name"]
                .as_str()
                .and_then(Subtitle::codec)
                .is_some_and(Subtitle::text)
                && let Ok(cues) = existing(path, index).await
                && valid_timing(&cues, t.duration)
            {
                tracks = Some(cues);
                break;
            }
        }
    }
    Ok(tracks)
}

enum Source {
    Chinese,
    Local,
    Foreign,
    Audio,
}

async fn lookup(t: &Task, language: &str) -> Option<Vec<Cue>> {
    match providers::search(Path::new(&t.path), language).await {
        Ok(Some(cues)) if valid_timing(&cues, t.duration) => Some(cues),
        Err(message) => {
            tracing::warn!(language, message, "subtitle lookup failed");
            None
        }
        _ => None,
    }
}

async fn resolve(pool: &db::Db, t: &Task) -> Work<(Vec<Cue>, Source)> {
    t.stage(pool, "查找同名中文字幕").await?;
    if let Some(cues) = lookup(t, "zh").await {
        return Ok((cues, Source::Chinese));
    }
    t.stage(pool, "检查外语字幕").await?;
    if let Some(cues) = local_tracks(t).await? {
        return Ok((cues, Source::Local));
    }
    t.stage(pool, "查找日语及其他外语字幕").await?;
    for language in ["ja", "en", "ko", "fr", "es", "de"] {
        if !t.valid() {
            return Err("文件已变化");
        }
        if let Some(cues) = lookup(t, language).await {
            return Ok((cues, Source::Foreign));
        }
    }
    let path = Path::new(&t.path);
    if !t.root.ends_with("/.private-video") {
        match opensubtitles::download(path).await {
            Ok(Some((cues, chinese))) if valid_timing(&cues, t.duration) => {
                return Ok((
                    cues,
                    if chinese {
                        Source::Chinese
                    } else {
                        Source::Foreign
                    },
                ));
            }
            Err(message) => tracing::warn!(message, "subtitle provider unavailable"),
            _ => {}
        }
    }
    t.stage(pool, "本地音轨转写").await?;
    Ok((transcribe(path).await?, Source::Audio))
}

async fn produce(pool: &db::Db, t: &Task) -> Work<(String, String)> {
    let (mut cues, source) = resolve(pool, t).await?;
    if !matches!(source, Source::Chinese) {
        if !t.valid() {
            return Err("文件已变化");
        }
        t.stage(pool, "翻译字幕").await?;
        providers::translate(&mut cues).await?;
    }
    t.stage(pool, "校时与质量检查").await?;
    let offset = if matches!(source, Source::Chinese | Source::Foreign) {
        audio_offset(Path::new(&t.path), &cues).await?
    } else {
        0
    };
    let source = match source {
        Source::Chinese => "匹配中文字幕",
        Source::Local => "字幕翻译",
        Source::Foreign => "外语字幕下载翻译",
        Source::Audio => "转写翻译",
    };
    let content = srt::render(&cues, t.duration, offset)?;
    Ok((
        content,
        format!("{source} · {} 条 · 偏移 {offset} 毫秒", cues.len()),
    ))
}

pub(super) async fn run(pool: &db::Db, t: &Task) -> Work<(String, bool)> {
    if media::hls::manifest(&t.path) {
        return Err("本地 HLS 暂不支持字幕分析");
    }
    if !t.valid() {
        return Err("文件已变化、状态不符或超过 6 小时");
    }
    let path = Path::new(&t.path);
    if t.review {
        return review(pool, t).await;
    }
    let bad = "无法写入独立外挂，请检查数据目录 sub 的权限或文件冲突";
    let root = media::captions::managed_root(true).ok_or(bad)?;
    let dir = media::captions::managed_dir(&root, &t.file_id, true).ok_or(bad)?;
    let mut target = dir.join("mymedia.zh.srt");
    // A job interrupted before upgrading may already have published its sibling.
    let legacy = path.with_extension("mymedia.zh.srt");
    if legacy.symlink_metadata().is_ok() && !target.try_exists().map_err(|_| bad)? {
        target = legacy;
    }
    let db_error = "更新字幕索引失败";
    let mut message = String::from("恢复已写入的字幕");
    if target.symlink_metadata().is_ok() {
        let digest = t.digest.as_deref().ok_or("已存在独立外挂，不会覆盖")?;
        if blake3::hash(&providers::local(&target).await?)
            .to_hex()
            .as_str()
            != digest
        {
            return Err("外挂文件已被替换，请人工核实");
        }
    } else {
        let (content, detail) = produce(pool, t).await?;
        let content = if crate::library::auto_import() {
            media::captions::simplified(&content, false)
        } else {
            content
        };
        message = detail;
        let digest = blake3::hash(content.as_bytes()).to_hex().to_string();
        let n=sql_query("UPDATE mymedia.subtitle_job j SET stage='写入独立外挂',digest=$2,updated=now()
            FROM mymedia.review_file f WHERE j.lease=$1::uuid AND j.item_id=f.id AND j.version=f.fingerprint AND f.path=$3
            AND (CASE WHEN j.auto_fill THEN f.media_info->>'captionReview' IS NULL
                 ELSE f.media_info->>'captionReview'='missing' END) AND coalesce(f.media_info->>'sidecar','no')='no'
            AND coalesce(f.media_info->>'chinese','')<>'yes'")
            .bind::<Text,_>(&t.lease).bind::<Text,_>(digest).bind::<Text,_>(&t.path)
            .execute(&mut db::connection(pool).await.map_err(|_|db_error)?).await.map_err(|_|db_error)?;
        if n != 1 || !t.valid() {
            return Err("文件或核查状态变化，已停止写入");
        }
        if dir.canonicalize().ok().as_ref() != Some(&dir) || target.parent() != Some(dir.as_path())
        {
            return Err(bad);
        }
        let mut staged = tempfile::NamedTempFile::new_in(&dir).map_err(|_| bad)?;
        staged.write_all(content.as_bytes()).map_err(|_| bad)?;
        staged.as_file().sync_all().map_err(|_| bad)?;
        if !t.valid() || dir.canonicalize().ok().as_ref() != Some(&dir) {
            return Err("写入前文件已变化");
        }
        staged.persist_noclobber(&target).map_err(|_| bad)?;
    }
    if !t.valid()
        || !sidecars::discover(&t.path, &t.file_id)
            .await
            .contains(&target)
    {
        return Err("外挂已保存，未能匹配本片，请人工复核");
    }
    let n=sql_query("UPDATE mymedia.catalog f SET revision=revision+1,claim=NULL,claimed_until=NULL,
        media_info=media_info||jsonb_build_object('sidecar','yes')
        FROM mymedia.subtitle_job j WHERE j.lease=$1::uuid AND f.id=j.item_id AND f.fingerprint=j.version AND f.path=$2 AND NOT f.removed")
        .bind::<Text,_>(&t.lease).bind::<Text,_>(&t.path).execute(&mut db::connection(pool).await.map_err(|_|db_error)?).await.map_err(|_|db_error)?;
    if n != 1 {
        return Err("数据库版本变化，请重扫字幕");
    }
    Ok((message, false))
}

// Require changing dialogue, not just Han characters shared with Japanese.
// Only keep normalized lines in memory for the duration of this review.
#[derive(Default)]
pub(super) struct Dialogue(Vec<String>);

impl Dialogue {
    pub(super) fn observe(&mut self, text: &str) -> bool {
        const MARKERS: &str = "你妳我他她们們这這哪么麼吗嗎吧呢啊没沒让讓还還说說怎谁誰";
        const WORDS: &[&str] = &[
            "觉得", "覺得", "就是", "不是", "可以", "那個", "那个", "的话", "的話", "真的", "实在",
            "實在", "不要", "已经", "已經", "毕竟", "畢竟", "一起", "到底", "居然",
        ];
        const COMMON: &str = "的了是不就要也很都在有去来來能太会會给給把个個好可真到看吃";
        for line in text.lines() {
            let han: String = line.chars().filter(|c| ('一'..='鿿').contains(c)).collect();
            if !(5..=32).contains(&han.chars().count())
                || line.chars().any(|c| {
                    ('ぁ'..='ヿ').contains(&c) || c.is_ascii_alphabetic() || "|/[]()".contains(c)
                })
                || (!han.contains(|c| MARKERS.contains(c))
                    && !WORDS.iter().any(|word| han.contains(word)))
                || han
                    .chars()
                    .filter(|c| MARKERS.contains(*c) || COMMON.contains(*c))
                    .count()
                    < 2
            {
                continue;
            }
            // Ignore repeated overlays even if OCR changes a prefix or suffix.
            let chars: Vec<_> = han.chars().collect();
            if chars.iter().all(|c| *c == chars[0])
                || self.0.iter().any(|old| {
                    chars
                        .windows(4)
                        .any(|w| old.contains(&w.iter().collect::<String>()))
                })
            {
                continue;
            }
            self.0.push(han);
            return true;
        }
        false
    }
}

async fn review(pool: &db::Db, t: &Task) -> Work<(String, bool)> {
    let temp = tempfile::tempdir_in(db::data()).map_err(|_| "无法创建抽帧目录")?;
    let image = temp.path().join("frame.png");
    let mut hits = Vec::new();
    let mut dialogue = Dialogue::default();
    let mut confirmed = Vec::new();
    let limit = media::captions::review_frames(t.duration);
    for i in 1..=limit {
        t.update_stage(pool, &format!("画面核查 {i}/{limit}"), i)
            .await?;
        if !t.valid() {
            return Err("抽帧前版本已变化");
        }
        // After the initial passes, check a wider region at new timestamps
        // for raised or bilingual subtitles. Never infer absence from silence.
        let offset = [0., 0.5, -0.25, 0.25, -0.125, 0.375][(i - 1) / 6];
        let time = t.duration * (((i - 1) % 6 + 1) as f64 + offset) / 7.;
        let _guard = resources::background_child(true).await;
        let mut capture = tool("ffmpeg");
        // Stack luminance and a red-ink mask for coloured text on light backgrounds.
        // Even a short clip needs three wide samples to confirm three distinct lines.
        let filter = if i <= limit - (limit / 3).max(3) {
            concat!(
                "crop=iw*0.78:ih*0.095:iw*0.11:ih*0.89,scale=1280:180:force_original_aspect_ratio=decrease,",
                "format=yuv444p,split[a][b];[a]extractplanes=y[y];",
                "[b]extractplanes=v,lut=y='if(gt(val,162),0,255)'[v];[y][v]vstack"
            )
        } else {
            "crop=iw:ih/4:0:ih-oh,scale=1280:400:force_original_aspect_ratio=decrease,format=gray"
        };
        capture
            .args([
                "-nostdin",
                "-v",
                "error",
                "-y",
                "-threads",
                "1",
                "-filter_threads",
                "1",
                "-protocol_whitelist",
                "file",
            ])
            .args([
                "-ss",
                &time.to_string(),
                "-i",
                &t.path,
                "-map",
                "0:V:0",
                "-frames:v",
                "1",
            ])
            .args(["-vf", filter, "-threads", "1"])
            .arg(&image);
        if !capture.status().await.is_ok_and(|s| s.success()) {
            return Err("无法抽取视频帧");
        }
        drop(_guard);
        // Tesseract's single-block layout can abort on an individual frame.
        let recognize = |mode: &str| {
            let mut ocr = tool("tesseract");
            ocr.env("OMP_THREAD_LIMIT", "1").arg(&image).args([
                "stdout",
                "-l",
                "chi_sim+chi_tra",
                "--psm",
                mode,
            ]);
            output(ocr, 65536)
        };
        let bytes = match recognize("6").await {
            Ok(bytes) => bytes,
            Err(_) => recognize("11")
                .await
                .map_err(|_| "两种布局均识别失败，请检查 Tesseract 和简繁中文模型")?,
        };
        let text = String::from_utf8_lossy(&bytes);
        if dialogue.observe(&text) {
            confirmed.push(format!("{time:.1} 秒"));
        }
        if text
            .chars()
            .filter(|ch| ('\u{3400}'..='\u{9fff}').contains(ch))
            .count()
            >= 3
        {
            hits.push(format!("{time:.1} 秒"));
        }
        tokio::fs::remove_file(&image)
            .await
            .map_err(|_| "抽帧异常，请重试")?;
        if confirmed.len() == 3 {
            if !t.valid() {
                return Err("核查期间文件已变化");
            }
            return Ok((
                format!(
                    "抽样 {i} 帧，识别到 3 处不同的中文对白 · {}",
                    confirmed.join("、")
                ),
                true,
            ));
        }
    }
    let detail = if hits.is_empty() {
        format!("抽样 {limit} 帧，未检出中文硬字幕")
    } else {
        format!(
            "抽样 {limit} 帧，存在疑似汉字，未识别到足够的中文对白 · {}",
            hits.join("、")
        )
    };
    Ok((detail, false))
}
