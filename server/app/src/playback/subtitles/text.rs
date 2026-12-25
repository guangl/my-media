use super::{MAX_BYTES, collect};
use crate::playback::{Session, process};
use axum::http::StatusCode;
use std::fmt::Write;

pub(super) async fn render(
    session: &Session,
    index: usize,
    start: u32,
) -> Result<String, StatusCode> {
    let mut cmd = process("ffmpeg");
    let end = u64::from(start) + 16;
    // FFmpeg may seek back to the preceding keyframe. Its WebVTT muxer
    // otherwise shifts every cue forward to avoid negative timestamps.
    let slice = session.input(&mut cmd, start.saturating_sub(16).into(), end as f64, true);
    cmd.args([
        "-to",
        &end.to_string(),
        "-map",
        &format!("0:s:{index}"),
        "-avoid_negative_ts",
        "disabled",
        "-f",
        "webvtt",
    ]);
    let bytes = collect(cmd, Some((session, slice)), MAX_BYTES).await?;
    text_window(&bytes, start)
}

// FFmpeg emits MM:SS.mmm or HH:MM:SS.mmm. Work in integer milliseconds
// so adjacent windows agree exactly, including cues spanning a seek.
fn vtt_ms(value: &str) -> Option<u64> {
    let (clock, millis) = value.split_once('.')?;
    let mut fields = clock.rsplit(':');
    let seconds = fields.next()?.parse::<u32>().ok()?;
    let minutes = fields.next()?.parse::<u32>().ok()?;
    let hours = fields.next().unwrap_or("0").parse::<u32>().ok()?;
    let ms = millis.parse::<u32>().ok()?;
    (fields.next().is_none() && minutes < 60 && seconds < 60 && ms < 1000 && millis.len() == 3)
        .then(|| u64::from(hours) * 3_600_000 + u64::from((minutes * 60 + seconds) * 1000 + ms))
}

pub(in crate::playback) fn text_window(bytes: &[u8], start: u32) -> Result<String, StatusCode> {
    let origin = u64::from(start) * 1000;
    let raw = std::str::from_utf8(bytes).map_err(|_| StatusCode::BAD_GATEWAY)?;
    let mut output = String::from("WEBVTT\n\n");
    for block in raw.split("\n\n") {
        let Some((timing, text)) = block.split_once('\n') else {
            continue;
        };
        let Some((from, to)) = timing.split_once(" --> ") else {
            continue;
        };
        let (end, settings) = to.split_at(to.find(' ').unwrap_or(to.len()));
        let (Some(a), Some(b)) = (vtt_ms(from), vtt_ms(end)) else {
            continue;
        };
        let a = a.saturating_sub(origin);
        let b = b.saturating_sub(origin).min(16_000);
        if a < b {
            let _ = writeln!(
                output,
                "00:{:02}.{:03} --> 00:{:02}.{:03}{settings}\n{}\n",
                a / 1000,
                a % 1000,
                b / 1000,
                b % 1000,
                text.trim_end_matches('\n')
            );
        }
    }
    Ok(output)
}
