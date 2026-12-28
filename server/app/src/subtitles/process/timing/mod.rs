//! Run local tools and record file receipts for the subtitle verifier.
use super::{output, tool};
use crate::{media, subtitles::Task};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    ops::{Deref, DerefMut},
    path::Path,
    time::Duration,
};
pub(super) use subtitle_core::timing::review::{Check, native};
use subtitle_core::{
    Work,
    timing::{
        review::{Audio, Inspector as Review, Mode},
        speech::Clip,
    },
};
use tokio::{process::Command, time::timeout};
pub(super) mod arrival;
#[cfg(test)]
#[path = "../../../../../tests/app/subtitles/process/timing/tests.rs"]
mod tests;
mod whisper;

#[derive(Default)]
pub(super) struct Inspector {
    review: Review,
    rejected_sources: BTreeMap<String, String>,
}
impl Deref for Inspector {
    type Target = Review;
    fn deref(&self) -> &Review {
        &self.review
    }
}
impl DerefMut for Inspector {
    fn deref_mut(&mut self) -> &mut Review {
        &mut self.review
    }
}
impl Audio for Task {
    async fn decode(&self, start: u32, length: u32) -> Work<Vec<u8>> {
        decode(&self.path, start, length).await
    }
    async fn no_audio(&self) -> bool {
        no_audio(&self.path).await
    }
    async fn model(&self, multilingual: bool) -> Option<(String, &'static str)> {
        whisper::model(multilingual).await
    }
    async fn recognize(
        &self,
        start: u32,
        model: &str,
        architecture: &str,
        mode: Mode,
    ) -> Option<Clip> {
        whisper::recognize(self, start, model, architecture, mode).await
    }
}
pub(super) async fn can_verify_japanese() -> bool {
    whisper::available().await
}

impl Inspector {
    pub(super) fn reject_file(&mut self, path: &Path, bytes: &[u8]) {
        self.rejected_sources.insert(
            media::captions::sidecar_key(path),
            blake3::hash(bytes).to_hex().to_string(),
        );
    }

    pub(super) fn rejected_sources(&self) -> &BTreeMap<String, String> {
        &self.rejected_sources
    }
}
// Only a confirmed video with no audio stream can bypass a decoder failure.
async fn no_audio(path: &str) -> bool {
    let Some(probe) = media::probe::inspect(path)
        .await
        .filter(|p| p.status.success())
    else {
        return false;
    };
    let Ok(info) = serde_json::from_slice::<Value>(&probe.stdout) else {
        return false;
    };
    media_probe_core::silent_video(&info)
}

fn audio(path: &str, start: u32, length: u32, rate: u32) -> Command {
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
        "-ss",
        &start.to_string(),
        "-i",
        path,
        "-map",
        "0:a:0",
        "-t",
        &length.to_string(),
        "-ac",
        "1",
        // Keep leading silence and gaps relative to the video timeline.
        "-af",
        &format!("aresample={rate},aresample=async=1:first_pts=0"),
    ]);
    cmd
}

async fn decode(path: &str, start: u32, length: u32) -> Work<Vec<u8>> {
    let mut cmd = audio(path, start, length, 8000);
    cmd.args(["-f", "s16le", "pipe:1"]);
    timeout(
        Duration::from_secs(90),
        output(cmd, u64::from(length) * 16000 + 32768),
    )
    .await
    .map_err(|_| "字幕校时音轨采样超时")?
}
