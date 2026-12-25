use crate::resources;
use media_fingerprint_core::{RATE, signatures};
use media_format_core::Container;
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
