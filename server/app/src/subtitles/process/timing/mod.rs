//! Timeline checks run before translating, while candidates can still be skipped.
use super::{output, tool};
use crate::{media, subtitles::Task};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
    time::Duration,
};
use subtitle_core::{
    Cue, Work,
    timing::{Alignment, Sample, compare, confirms_zero, within},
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
    japanese: whisper::Japanese,
    chinese: whisper::Chinese,
    version: String,
    rejected: bool,
    refused: HashSet<blake3::Hash>,
    rejected_sources: BTreeMap<String, String>,
    conflict: bool,
}

// Compare parsed cues, so changing the BOM, line endings or sequence numbers
// cannot make a rejected subtitle look new at another provider.
fn identity(cues: &[Cue]) -> blake3::Hash {
    let mut hash = blake3::Hasher::new();
    for cue in cues {
        hash.update(&cue.start.to_le_bytes());
        hash.update(&cue.end.to_le_bytes());
        hash.update(cue.text.trim().as_bytes());
        hash.update(&[0]);
    }
    hash.finalize()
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

    pub(super) fn rejected_sources(&self) -> Option<String> {
        (!self.rejected_sources.is_empty())
            .then(|| serde_json::to_string(&self.rejected_sources).ok())
            .flatten()
    }

    pub(super) fn rejected(&self) -> bool {
        self.rejected
    }

    // A language label belongs to the individual source. Another station can
    // correctly identify those same cues and make them usable for translation.
    pub(super) fn reject_candidate(&mut self) {
        self.rejected = true;
    }

    // A timing failure belongs to the cues regardless of the source label.
    fn reject_timeline(&mut self, cues: &[Cue]) {
        self.reject_candidate();
        self.refused.insert(identity(cues));
    }

    pub(super) async fn japanese(&mut self, t: &Task, cues: &[Cue]) -> Work<Option<Check>> {
        if !t.valid() || !t.auto_enabled() {
            return Err("任务已失效");
        }
        if self.refused.contains(&identity(cues)) || !within(cues, t.duration, 0) {
            return Ok(None);
        }
        let alignment = self.japanese.verify(t, cues).await;
        if !t.valid() || !t.auto_enabled() {
            return Err("任务已失效");
        }
        if alignment != Some(Alignment::Consistent(0)) {
            self.reject_timeline(cues);
            self.conflict |= alignment == Some(Alignment::Conflict);
            return Ok(None);
        }
        Ok(Some(Check {
            offset: 0,
            detail: "已核对多段日语原声对白，时间一致",
        }))
    }

    pub(super) async fn inspect(&mut self, t: &Task, cues: &[Cue]) -> Work<Option<Check>> {
        self.compare_candidate(t, cues, None).await
    }

    pub(super) async fn by_title(
        &mut self,
        t: &Task,
        cues: &[Cue],
        label: &str,
    ) -> Work<Option<Check>> {
        self.compare_candidate(t, cues, Some(label)).await
    }

    async fn compare_candidate(
        &mut self,
        t: &Task,
        cues: &[Cue],
        title_language: Option<&str>,
    ) -> Work<Option<Check>> {
        if !t.valid() || (!self.version.is_empty() && self.version != t.version) {
            return Err("核对字幕时影片已变化");
        }
        if !self.refused.is_empty() && self.refused.contains(&identity(cues)) {
            return Ok(None);
        }
        if !within(cues, t.duration, 0) {
            self.reject_timeline(cues);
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
        if t.private_media()
            && title_language.is_some()
            && !self.conflict
            && alignment == Alignment::Inconclusive
            && t.duration > 300.
            && confirms_zero(&self.samples, cues)
            && t.valid()
            && t.auto_enabled()
        {
            return Ok(Some(Check {
                offset: 0,
                detail: "前中后三段音轨与字幕活动峰值均为零偏移",
            }));
        }
        let chinese = title_language.is_some_and(media::language::chinese);
        let spoken = if alignment == Alignment::Inconclusive
            && enough
            && self.samples.iter().any(Sample::audible)
        {
            if chinese {
                self.chinese.verify(t, cues).await
            } else {
                self.speech.compare(t, cues, self.conflict).await
            }
        } else {
            None
        };
        if !t.valid() {
            return Err("核对字幕时影片已变化");
        }
        let evidence = spoken.unwrap_or(alignment);
        if title_language.is_some() && evidence == Alignment::Inconclusive {
            // A weak title match cannot prove a version. This is not proof
            // of an offset conflict for the same text from a stronger source.
            self.reject_candidate();
            return Ok(None);
        }
        self.conflict |= evidence == Alignment::Conflict;
        // Once different cuts have been observed, bounds alone cannot prove
        // that a replacement belongs to the video.
        let mut result = if self.conflict && evidence == Alignment::Inconclusive {
            None
        } else {
            checked(cues, t.duration, evidence)
        };
        if spoken.is_some()
            && let Some(check) = &mut result
        {
            check.detail = if chinese {
                "已核对多段中文原声对白，时间一致"
            } else if check.offset == 0 {
                "已核对两段原声对白，未发现明显偏移"
            } else {
                "已按两段原声对白校时"
            };
        }
        if result.is_none() {
            self.reject_timeline(cues);
        }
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
