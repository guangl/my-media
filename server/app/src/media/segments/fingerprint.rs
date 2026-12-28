use crate::infrastructure::resources;
use media_fingerprint_core::{RATE, signatures};
use media_format_core::Container;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::process::Stdio;
use tokio::process::Command;

pub(crate) async fn extract(path: &str, start: f64, length: f64, visual: bool) -> Option<Vec<u64>> {
    Some(samples(path, start, length, visual).await?.0)
}

// The second stream records spectral changes for long themes, independently
// of the absolute signatures used for file comparison and short clips.
pub(crate) async fn samples(
    path: &str,
    start: f64,
    length: f64,
    visual: bool,
) -> Option<(Vec<u64>, Vec<u64>)> {
    if Container::path(path) == Container::Hls {
        return None;
    }
    let _guard = resources::background_child(true).await;
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-threads",
        "1",
        "-filter_threads",
        "1",
        "-ss",
        &start.to_string(),
        "-i",
        path,
        "-t",
        &length.to_string(),
    ]);
    if visual {
        cmd.args([
            "-map",
            "0:V:0",
            "-vf",
            "fps=4,scale=9:8:flags=area,format=gray",
            "-f",
            "rawvideo",
        ]);
    } else {
        cmd.args([
            "-map",
            "0:a:0",
            "-ac",
            "1",
            "-ar",
            &RATE.to_string(),
            "-f",
            "s16le",
        ]);
    }
    let output = cmd
        .arg("pipe:1")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }
    tokio::task::spawn_blocking(move || signatures(&output.stdout, visual))
        .await
        .ok()
}

// Read only the two edge windows, without decoding the video or storing the subtitle text.
pub(crate) async fn caption_themes(path: &str, duration: f64) -> Vec<Value> {
    let mut marks = Vec::new();
    if duration < 480. || !path.to_ascii_lowercase().ends_with(".mkv") {
        return marks;
    }
    for (kind, offset) in [("op", 0.), ("ed", duration - 240.)] {
        let _guard = resources::background_child(true).await;
        let output = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-protocol_whitelist",
                "file",
                "-ss",
                &offset.to_string(),
                "-i",
                path,
                "-t",
                "240",
                "-map",
                "0:s:0",
                "-c:s",
                "copy",
                "-fs",
                "2097152",
                "-f",
                "ass",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output()
            .await;
        if let Ok(out) = output
            && out.status.success()
            && out.stdout.len() < 2_097_152
            && let Ok(text) = std::str::from_utf8(&out.stdout)
            && let Some((start, end)) = caption_bounds(text, kind)
        {
            marks.push(json!({"kind":kind,"start":start+offset,"end":end+offset,"source":"subtitle","theme":true,"bounded":true}));
        }
    }
    marks
}

fn seconds(value: &str) -> Option<f64> {
    let mut parts = value.trim().split(':');
    let hour = parts.next()?.parse::<u32>().ok()?;
    let minute = parts.next()?.parse::<u32>().ok()?;
    let second = parts.next()?.parse::<f64>().ok()?;
    (minute < 60 && (0. ..60.).contains(&second) && parts.next().is_none())
        .then_some(f64::from(hour) * 3600. + f64::from(minute) * 60. + second)
}

pub(super) fn caption_bounds(text: &str, kind: &str) -> Option<(f64, f64)> {
    let mut styles = BTreeMap::<String, Vec<(f64, f64)>>::new();
    let mut dialogue = Vec::new();
    for line in text
        .lines()
        .filter_map(|line| line.strip_prefix("Dialogue:"))
    {
        let mut fields = line.splitn(5, ',').skip(1);
        let Some(start) = seconds(fields.next()?) else {
            continue;
        };
        let end = seconds(fields.next()?)?;
        if end <= start {
            return None;
        }
        let style = fields.next()?.trim().to_ascii_lowercase();
        let label = style.trim_end_matches(|c: char| c.is_ascii_digit());
        if matches!(
            label,
            "op" | "opj" | "opc" | "opening" | "ed" | "edj" | "edc" | "ending"
        ) && (label.starts_with(kind) || (kind == "ed" && label == "ending"))
        {
            styles.entry(style).or_default().push((start, end));
        } else {
            dialogue.push((start, end));
        }
    }
    // Require parallel lines with matching timings, no dialogue inside the
    // interval and a return to normal captions afterwards (including previews).
    let mut groups = styles.values();
    let cues = groups.next()?;
    if styles.len() < 2 || cues.len() < 10 || !groups.all(|other| other == cues) {
        return None;
    }
    let start = cues.first()?.0;
    let end = cues.last()?.1;
    if !(60. ..=151.).contains(&(end - start))
        || end > 240.
        || cues
            .windows(2)
            .any(|pair| !(-0.1..=4.).contains(&(pair[1].0 - pair[0].1)))
        || dialogue.iter().any(|&(a, b)| a < end && b > start)
        || !dialogue.iter().any(|&(a, _)| a >= end)
    {
        return None;
    }
    Some((start, end))
}
