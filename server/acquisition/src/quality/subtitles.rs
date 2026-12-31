//! Keep selectable subtitles and their font attachments on the original timeline.
use super::safe;
use crate::{
    Result,
    delivery::{self, probe},
    num,
    playback::{diagnostics, run},
    rows, s,
};
use media_organizer_core::disk::delivery as disk;
use regex::Regex;
use serde_json::{Value, json};
use std::{path::Path, process::Command};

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

pub(crate) fn synchronize(old: &Path, src: &Path, duration: f64, updated: f64) -> Result<()> {
    if (duration - updated).abs() > 0.25 {
        return Err(SYNC);
    }
    same_audio(old, src, duration)
}
pub(super) fn needs_mapping(
    old: &Path,
    src: &Path,
    duration: f64,
    updated: f64,
    position: Option<f64>,
) -> bool {
    (duration - updated).abs() > 0.25
        || (duration >= 10.
            && (synchronize(old, src, duration, updated).is_err()
                || position.is_some_and(|pos| pos > 0. && !same_scene(old, src, duration, pos))))
}

// A short change at the resume point can fall between the three regular probes.
pub(super) fn same_scene(old: &Path, src: &Path, duration: f64, position: f64) -> bool {
    if !(0.0..duration).contains(&position) || duration < 4. {
        return false;
    }
    let start = (position - 2.).clamp(0., duration - 4.);
    matches!((sample(old, start), sample(src, start)), (Ok(a), Ok(b)) if aligned(&a, &b))
}

// An alternate release can include extra closing material. Only accept an
// extension when the original timeline is still present through its last scene.
pub(super) fn verify_extension(old: &Path, src: &Path, current: &Value, actual: &mut Value) {
    let duration = current["duration"].as_f64().unwrap_or_default();
    let extra = actual["duration"].as_f64().unwrap_or_default() - duration;
    if duration >= 600.
        && extra > (duration * 0.01).min(60.)
        && extra <= (duration * 0.10).min(120.)
        && same_audio(old, src, duration).is_ok()
        && matches!((sample(old,duration-10.),sample(src,duration-10.)),(Ok(a),Ok(b)) if aligned(&a,&b))
    {
        actual["_verifiedExtension"] = json!(true);
    }
}

fn same_audio(old: &Path, src: &Path, duration: f64) -> Result<()> {
    for fraction in [0.1, 0.5, 0.9] {
        let t = (duration - 4.) * fraction;
        if !aligned(&sample(old, t)?, &sample(src, t)?) {
            return Err(SYNC);
        }
    }
    Ok(())
}

// A missing label alone says nothing about the dub. Only infer a single
// unlabeled track when multiple independent samples agree on the same timeline.
fn confirm_language(old: &Path, src: &Path, duration: f64) -> Result<()> {
    let mut matched = 0;
    for fraction in [0.1, 0.5, 0.9] {
        let t = (duration - 4.) * fraction;
        if aligned(&sample(old, t)?, &sample(src, t)?) {
            matched += 1;
        }
    }
    if matched == 3 {
        return Ok(());
    }
    // One scene may be silent or edited. Require two additional independent
    // matches at the same threshold rather than accepting a weak correlation.
    if matched == 2 && duration >= 120. {
        for fraction in [0.3, 0.7] {
            let t = (duration - 4.) * fraction;
            if !aligned(&sample(old, t)?, &sample(src, t)?) {
                return Err(SYNC);
            }
        }
        return Ok(());
    }
    Err(SYNC)
}

pub(super) fn recover_language(old: &Path, src: &Path, current: &Value, actual: &mut Value) {
    let [lang] = rows(&current["languages"]) else {
        return;
    };
    if lang != "und"
        && rows(&actual["languages"]) == [json!("und")]
        && crate::model::matches("^[a-z]{3}$", s(lang))
        && confirm_language(old, src, current["duration"].as_f64().unwrap_or_default()).is_ok()
    {
        actual["languages"] = current["languages"].clone();
        actual["_language"] = lang.clone();
    }
}

pub(super) fn verify_tracks(current: &Value, actual: &Value, output: &Value) -> Result<()> {
    for field in ["subtitleCount", "attachmentCount"] {
        if num(&output[field]) != num(&current[field]) + num(&actual[field]) {
            return Err(REMUX);
        }
    }
    Ok(())
}

const TIMESTAMP: &str = "封装失败，音视频时间戳异常";
const SUB_TIME: &str = "封装失败，字幕时间戳异常";
const MUX: &str = "封装失败，FFmpeg 无法写入目标容器";
const TRACKS: &str = "封装后音视频轨道或时长不一致";

fn classify(log: &str) -> &'static str {
    if log.contains("No space left on device") {
        return "磁盘空间不足";
    }
    if log.contains("Permission denied") {
        return "媒体暂时无法读写";
    }
    if log.contains("Non-monotonic DTS") {
        return if log.contains("[sost#") {
            SUB_TIME
        } else {
            TIMESTAMP
        };
    }
    if log.contains("Subtitle") || log.contains("[sost#") {
        return "封装失败，字幕转换失败";
    }
    if log.contains("Could not find tag") || log.contains("not supported in container") {
        return "封装失败，目标容器不支持源编码";
    }
    MUX
}

// Only permit an equal DTS or a small cluster of overlapping mov_text cues.
// A backward audio/video jump or an unrecognized diagnostic is never repaired.
fn correctable(log: &str) -> bool {
    let stamp = Regex::new(r"Non-monotonic DTS; previous: (-?\d+), current: (-?\d+);").unwrap();
    let mut found = false;
    for line in log
        .lines()
        .filter(|line| line.contains("Non-monotonic DTS"))
    {
        let Some(c) = stamp.captures(line) else {
            return false;
        };
        let (Ok(a), Ok(b)) = (c[1].parse::<i64>(), c[2].parse::<i64>()) else {
            return false;
        };
        let limit = if line.contains("/mov_text ") { 64 } else { 0 };
        if !(0..=limit).contains(&(i128::from(a) - i128::from(b))) {
            return false;
        }
        found = true;
    }
    found
}

pub(super) fn remux(cmd: &Command, format: &str) -> Result<()> {
    let invoke = |flags: &[&str]| {
        diagnostics(
            Command::new(cmd.get_program())
                .args(flags)
                .args(cmd.get_args()),
            3600,
        )
        .map_err(|_| "封装失败，FFmpeg 未能运行或超时")
    };
    let (ok, log) = invoke(&["-v", "error", "-xerror"])?;
    if ok {
        return Ok(());
    }
    if !matches!(format, "mp4" | "mov") || !correctable(&log) {
        return Err(classify(&log));
    }
    let (ok, retry) = invoke(&["-v", "repeat+level+warning", "-max_error_rate", "0"])?;
    if !ok
        || ["[error]", "[fatal]", "[panic]", "corrupt"]
            .iter()
            .any(|key| retry.contains(key))
    {
        return Err(classify(&retry));
    }
    // Some mov_text muxers silently resolve equal DTS on retry. Still
    // reject any reported jump outside the bounds and verify the output.
    let subtitle_only = log
        .lines()
        .filter(|line| line.contains("Non-monotonic DTS"))
        .all(|line| line.contains("[sost#") && line.contains("/mov_text "));
    if !correctable(&retry) && (!subtitle_only || retry.contains("Non-monotonic DTS")) {
        return Err(classify(&log));
    }
    Ok(())
}

pub(super) fn same_timing(a: &Value, b: &Value) -> bool {
    let close = |x: &Value, y: &Value| matches!((x.as_f64(),y.as_f64()),(Some(x),Some(y)) if (x-y).abs()<=0.25);
    match (
        a["streamDurations"].as_array(),
        b["streamDurations"].as_array(),
    ) {
        (Some(x), Some(y)) if !x.is_empty() => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| close(x, y))
        }
        _ => close(&a["duration"], &b["duration"]),
    }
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
) -> Result<disk::StagedFile> {
    let target = delivery::ext(old);
    let carry = target == "mkv"
        && num(&current["subtitleCount"]) > 0
        && (actual["_verifiedExtension"] == true
            || synchronize(
                old,
                src,
                current["duration"].as_f64().unwrap_or_default(),
                actual["duration"].as_f64().unwrap_or_default(),
            )
            .is_ok());
    if !carry && target == delivery::ext(src) && actual["_language"].is_null() {
        return disk::stage(src, old);
    }
    let format = match target.as_str() {
        "mkv" => "matroska",
        "mp4" | "m4v" => "mp4",
        "mov" => "mov",
        "ts" => "mpegts",
        "webm" => "webm",
        "avi" => "avi",
        _ => return Err("封装失败，不支持原文件容器"),
    };
    let tmp = disk::temporary(old)?;
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-nostdin", "-y", "-protocol_whitelist", "file", "-i"])
        .arg(src);
    if carry {
        cmd.args(["-protocol_whitelist", "file", "-i"]).arg(old);
    }
    cmd.args(["-map", "0:V", "-map", "0:a", "-c", "copy"]);
    if let Some(lang) = actual["_language"].as_str() {
        cmd.args(["-metadata:s:a:0", &format!("language={lang}")]);
    }
    let mut mapped_subtitles = 0;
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
                mapped_subtitles += 1;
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
    remux(cmd.args(["-f", format]).arg(tmp.path()), format)?;
    let mut output = probe(tmp.path())?;
    if format == "matroska" {
        verify_tracks(if carry { current } else { &Value::Null }, actual, &output)?;
    } else if num(&output["subtitleCount"]) != mapped_subtitles {
        return Err("封装后字幕轨道数不一致");
    }
    if !same_timing(actual, &output)
        || [
            "width",
            "height",
            "codec",
            "audioCount",
            "channels",
            "languages",
        ]
        .iter()
        .any(|k| output[*k] != actual[*k])
    {
        return Err(TRACKS);
    }
    if actual["_verifiedExtension"] == true {
        output["_verifiedExtension"] = json!(true);
    }
    safe(current, &output, job, automatic)?;
    disk::sync_stage(&tmp)?;
    Ok(tmp)
}

#[cfg(test)]
#[path = "../../tests/unit/quality/subtitles/tests.rs"]
mod tests;
