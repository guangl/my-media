use super::Task;
use crate::{infrastructure::db, infrastructure::resources, media};
use media_format_core::Subtitle;
use std::{path::Path, process::Stdio};
use subtitle_core::{self as srt, Cue, Work};
use tokio::{io::AsyncReadExt, process::Command};

mod discover;
mod local;
mod publish;
mod render;
pub(super) mod repetition;
mod resolve;
mod review;
#[cfg(test)]
#[path = "../../../../tests/app/subtitles/process/tests.rs"]
mod tests;
mod timing;
mod transcription;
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
    ffmpeg_at(path, 0)
}

fn ffmpeg_at(path: &Path, start: i64) -> Command {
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
    if start > 0 {
        cmd.arg("-ss").arg(format!("{start}ms"));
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
