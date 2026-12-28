//! Keep selectable subtitles and their font attachments on the original timeline.
use super::safe;
use crate::{
    Result,
    delivery::{self, probe},
    num,
    playback::run,
    rows, s,
};
use serde_json::Value;
use std::{path::Path, process::Command};
use tempfile::NamedTempFile;

const SYNC: &str = "未确认原字幕与新版同步";
const REMUX: &str = "字幕或附件封装核验失败";

fn sample(path: &Path, start: f64) -> Result<Vec<f64>> {
    let bytes = run(
        Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-xerror",
                "-protocol_whitelist",
                "file",
                "-ss",
                &start.to_string(),
                "-i",
            ])
            .arg(path)
            .args([
                "-map", "0:a:0", "-t", "4", "-ac", "1", "-ar", "2000", "-f", "s16le", "pipe:1",
            ]),
        45,
    )?;
    Ok(bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| f64::from(i16::from_le_bytes(*b)))
        .collect())
}

// Compare downmixed waveforms at three distant points. Allow 80 ms of encoder
// delay. Silence, different audio edits and insufficient data fail closed.
pub(super) fn aligned(a: &[f64], b: &[f64]) -> bool {
    let len = a.len().min(b.len());
    if len < 6000 {
        return false;
    }
    let x = &a[160..len - 160];
    let power = x.iter().map(|v| v * v).sum::<f64>();
    (0..=320).any(|offset| {
        let y = &b[offset..offset + x.len()];
        let cross = x.iter().zip(y).map(|(v, w)| v * w).sum::<f64>();
        let other = y.iter().map(|v| v * v).sum::<f64>();
        cross > 0.8 * (power * other).sqrt()
    })
}

pub(super) fn synchronize(old: &Path, src: &Path, duration: f64, updated: f64) -> Result<()> {
    if (duration - updated).abs() > 0.25 {
        return Err(SYNC);
    }
    for fraction in [0.1, 0.5, 0.9] {
        let t = (duration - 4.) * fraction;
        if !aligned(&sample(old, t)?, &sample(src, t)?) {
            return Err(SYNC);
        }
    }
    Ok(())
}

pub(super) fn verify_tracks(current: &Value, actual: &Value, output: &Value) -> Result<()> {
    for field in ["subtitleCount", "attachmentCount"] {
        if num(&output[field]) != num(&current[field]) + num(&actual[field]) {
            return Err(REMUX);
        }
    }
    Ok(())
}

// Keep the original path and extension so the catalogue, sidecars and resume
// history remain bound to the same item. Never re-encode video or audio.
pub(super) fn stage(
    old: &Path,
    src: &Path,
    current: &Value,
    actual: &Value,
    job: &Value,
    automatic: bool,
) -> Result<NamedTempFile> {
    let target = delivery::ext(old);
    let carry = target == "mkv"
        && num(&current["subtitleCount"]) > 0
        && synchronize(
            old,
            src,
            current["duration"].as_f64().unwrap_or_default(),
            actual["duration"].as_f64().unwrap_or_default(),
        )
        .is_ok();
    if !carry && target == delivery::ext(src) {
        return delivery::stage(src, old);
    }
    let format = match target.as_str() {
        "mkv" => "matroska",
        "mp4" | "m4v" => "mp4",
        "mov" => "mov",
        "ts" => "mpegts",
        "webm" => "webm",
        "avi" => "avi",
        _ => return Err(REMUX),
    };
    let tmp = NamedTempFile::new_in(old.parent().unwrap()).map_err(|_| REMUX)?;
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-y",
        "-protocol_whitelist",
        "file",
        "-i",
    ])
    .arg(src);
    if carry {
        cmd.args(["-protocol_whitelist", "file", "-i"]).arg(old);
    }
    cmd.args(["-map", "0:V", "-map", "0:a", "-c", "copy"]);
    if format == "matroska" {
        cmd.args(["-map", "0:s?", "-map", "0:t?"]);
        // MP4 timed text is not a Matroska subtitle codec.
        for (i, codec) in rows(&actual["subtitleCodecs"]).iter().enumerate() {
            if codec == "mov_text" {
                cmd.args([&format!("-c:s:{i}"), "srt"]);
            }
        }
        if carry {
            cmd.args(["-map", "1:s", "-map", "1:t?"]);
            // Keep carried subtitles selectable without forcing them over burned text.
            for i in num(&actual["subtitleCount"])
                ..num(&actual["subtitleCount"]) + num(&current["subtitleCount"])
            {
                cmd.args([&format!("-disposition:s:{i}"), "0"]);
            }
        }
    } else if matches!(format, "mp4" | "mov" | "webm") {
        // Bitmap subtitles and font attachments cannot be copied to these
        // containers. The scanner checks the installed version for missing text.
        for (i, codec) in rows(&actual["subtitleCodecs"]).iter().enumerate() {
            if matches!(
                s(codec),
                "ass" | "ssa" | "subrip" | "mov_text" | "webvtt" | "text"
            ) {
                cmd.args(["-map", &format!("0:s:{i}")]);
            }
        }
        cmd.args([
            "-c:s",
            if format == "webm" {
                "webvtt"
            } else {
                "mov_text"
            },
        ]);
    }
    run(cmd.args(["-f", format]).arg(tmp.path()), 3600).map_err(|_| REMUX)?;
    let output = probe(tmp.path())?;
    if format == "matroska" {
        verify_tracks(if carry { current } else { &Value::Null }, actual, &output)?;
    }
    if ["width", "height", "codec", "audioCount", "channels"]
        .iter()
        .any(|k| output[*k] != actual[*k])
    {
        return Err(REMUX);
    }
    safe(current, &output, job, automatic)?;
    delivery::sync_stage(&tmp)?;
    Ok(tmp)
}
