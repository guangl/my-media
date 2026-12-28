//! Timeline checks run before translating, while candidates can still be skipped.
use super::{output, tool};
use crate::{media, subtitles::Task};
use serde_json::Value;
use std::time::Duration;
use subtitle_core::{
    Cue, Work,
    timing::{Alignment, Sample, compare, within},
};
use tokio::{process::Command, time::timeout};

pub(super) mod arrival;
#[cfg(test)]
mod tests;
mod whisper;

#[derive(Debug, Clone, Copy)]
pub(super) struct Check {
    pub(super) offset: i64,
    pub(super) detail: &'static str,
}

// Embedded and transcribed cues already use the timeline of this exact file.
pub(super) fn native(cues: &[Cue], duration: f64) -> Option<Check> {
    within(cues, duration, 0).then_some(Check {
        offset: 0,
        detail: "已核对片内时间范围",
    })
}

#[derive(Default)]
pub(super) struct Inspector {
    samples: Vec<Sample>,
    speech: whisper::Evidence,
    version: String,
    rejected: bool,
}

impl Inspector {
    pub(super) fn rejected(&self) -> bool {
        self.rejected
    }

    pub(super) async fn inspect(&mut self, t: &Task, cues: &[Cue]) -> Work<Option<Check>> {
        if !t.valid() || (!self.version.is_empty() && self.version != t.version) {
            return Err("核对字幕时影片已变化");
        }
        if !within(cues, t.duration, 0) {
            self.rejected = true;
            return Ok(None);
        }
        // At least two independent windows with three spans each are needed.
        let enough = t.duration >= 90. && cues.len() >= 6;
        if enough && self.version.is_empty() {
            self.samples = match sample(t).await {
                // An explicitly silent film can still have valid subtitles.
                Err(_) if t.valid() && no_audio(&t.path).await && t.valid() => Vec::new(),
                result => result?,
            };
            self.version.clone_from(&t.version);
        }
        let alignment = if enough {
            compare(&self.samples, cues)
        } else {
            Alignment::Inconclusive
        };
        let spoken = if alignment == Alignment::Inconclusive
            && enough
            && self.samples.iter().any(Sample::audible)
        {
            self.speech.compare(t, cues).await
        } else {
            None
        };
        if !t.valid() {
            return Err("核对字幕时影片已变化");
        }
        let mut result = checked(cues, t.duration, spoken.unwrap_or(alignment));
        if spoken.is_some()
            && let Some(check) = &mut result
        {
            check.detail = if check.offset == 0 {
                "已核对两段原声对白，未发现明显偏移"
            } else {
                "已按两段原声对白校时"
            };
        }
        self.rejected |= result.is_none();
        Ok(result)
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
    info["streams"].as_array().is_some_and(|streams| {
        streams.iter().any(|s| s["codec_type"] == "video")
            && !streams.iter().any(|s| s["codec_type"] == "audio")
    })
}

fn checked(cues: &[Cue], duration: f64, alignment: Alignment) -> Option<Check> {
    match alignment {
        Alignment::Conflict => None,
        Alignment::Consistent(offset) => within(cues, duration, offset).then_some(Check {
            offset,
            detail: if offset == 0 {
                "已核对多段音轨，时间一致"
            } else {
                "已按多段音轨校时"
            },
        }),
        Alignment::Inconclusive => Some(Check {
            offset: 0,
            detail: "音轨或对白证据不足，仅核对时间范围",
        }),
    }
}

// Spend at most the original five minutes of decoded audio per file. Seek to
// each third on long films and avoid duplicate seeks on shorter episodes.
async fn sample(t: &Task) -> Work<Vec<Sample>> {
    let duration = t.duration as u32;
    let length = (duration / 3).min(100);
    let mut samples = Vec::with_capacity(3);
    if duration <= 300 {
        let pcm = decode(&t.path, 0, length * 3).await?;
        for (i, bytes) in pcm.chunks(length as usize * 16000).take(3).enumerate() {
            samples.push(Sample::pcm(i as u32 * length, bytes));
        }
    } else {
        for i in [1, 3, 5] {
            if !t.valid() {
                return Err("核对字幕时影片已变化");
            }
            let start = duration * i / 6 - length / 2;
            let pcm = decode(&t.path, start, length).await?;
            samples.push(Sample::pcm(start, &pcm));
        }
    }
    if !t.valid() {
        return Err("核对字幕时影片已变化");
    }
    Ok(samples)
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
