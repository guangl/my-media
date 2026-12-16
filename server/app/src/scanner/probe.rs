use super::{discs, files::File};
use crate::metrics;
use serde_json::Value;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

pub(super) const TRANSIENT: &str = "探测失败或超时";
static PROBES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
pub(super) async fn probe(f: &File, music: bool) -> (String, String, f64, Value) {
    let first = attempt(f, music).await;
    if first.0 != TRANSIENT {
        return first;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    attempt(f, music).await
}

async fn attempt(f: &File, music: bool) -> (String, String, f64, Value) {
    if f.bytes == 0 {
        return ("空文件".into(), String::new(), 0., serde_json::json!({}));
    }
    let Some(out) = inspect(&f.path).await else {
        let reason = if discs::image(&f.path) {
            "无法识别原盘主视频，请使用 ISO 9660 或 UDF 镜像或原盘目录"
        } else {
            TRANSIENT
        };
        return (reason.into(), String::new(), 0., serde_json::json!({}));
    };
    let v: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let tracks = v["streams"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let codec = |kind: &str| {
        tracks
            .iter()
            .find(|s| s["codec_type"] == kind && s["disposition"]["attached_pic"] != 1)
            .and_then(|s| s["codec_name"].as_str())
            .unwrap_or("")
    };
    let duration = v["format"]["duration"]
        .as_str()
        .and_then(|n| n.parse::<f64>().ok())
        .unwrap_or_default();
    let container = v["format"]["format_name"].as_str().unwrap_or("");
    let issue = if !out.status.success() || container.is_empty() || !out.stderr.is_empty() {
        "容器损坏或文件不完整"
    } else if !music && codec("video").is_empty() {
        "缺少视频轨"
    } else if codec("audio").is_empty() {
        "缺少音频轨"
    } else if music
        && !matches!(codec("audio"), "flac" | "alac" | "ape")
        && !codec("audio").starts_with("pcm_")
        && !codec("audio").starts_with("dsd_")
    {
        "仅接受无损音频"
    } else if !duration.is_finite() || duration <= 0. {
        "时长异常"
    } else {
        ""
    };
    if issue.is_empty() && !music && container.contains("matroska") {
        let origin = v["format"]["start_time"]
            .as_str()
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or_default();
        let path = f.path.clone();
        let version = f.version.clone();
        let _ = tokio::task::spawn_blocking(move || {
            crate::playback::matroska::lookup(&path, &version, duration, origin)
        })
        .await;
    }
    let mut info = format!(
        "{container} · {} / {} · {duration:.1} 秒",
        codec("video"),
        codec("audio")
    );
    if discs::image(&f.path) {
        info = format!("ISO 主视频 · {info}");
    }
    if music {
        info = format!("{} · {duration:.1} 秒", codec("audio"));
    } else if !subtitles_ok(Path::new(&f.path)) {
        info.push_str(" · 外挂字幕异常")
    }
    (issue.into(), info, duration, {
        let mut info = super::tracks::describe(tracks, duration);
        if !music && let Some(marks) = crate::segments::chapters(&v, duration) {
            info["segments"] = marks;
        }
        info
    })
}

fn subtitles_ok(path: &Path) -> bool {
    for ext in ["srt", "ass", "ssa", "vtt"] {
        let p = path.with_extension(ext);
        if !p.symlink_metadata().is_ok_and(|m| m.is_file()) {
            continue;
        }
        let Ok(file) = std::fs::File::open(p) else {
            return false;
        };
        let mut data = vec![];
        if file.take(262144).read_to_end(&mut data).is_err() {
            return false;
        }
        let s = String::from_utf8_lossy(&data);
        if !s.contains(if matches!(ext, "ass" | "ssa") {
            "[Events]"
        } else {
            "-->"
        }) {
            return false;
        }
    }
    true
}

pub(super) fn below(seconds: f64, min: u32) -> bool {
    seconds > 0. && seconds < f64::from(min)
}

// The rate-limited reader needs HTTP for seeking, but its input must remain
// a single video. Exclude playlist and manifest demuxers with nested URLs.
pub(crate) fn limit_network_input(cmd: &mut tokio::process::Command) {
    cmd.args(["-format_whitelist", "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,mpegts,mpeg,mpegvideo,flv,asf,asf_o,xmv,h264,hevc,av1,ivf"]);
}

pub(crate) async fn inspect(path: &str) -> Option<std::process::Output> {
    let _permit = PROBES.acquire().await.unwrap();
    let _child = metrics::Counter::enter(&metrics::CHILDREN);
    metrics::PROBES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let source;
    let path = if discs::image(path) {
        source = discs::title(path, 1).await?.layout.input(path)?;
        source.as_str()
    } else {
        path
    };
    let mut cmd = tokio::process::Command::new("ffprobe");
    if path.starts_with("http://127.0.0.1:") {
        limit_network_input(&mut cmd);
    }
    cmd.args([
        "-v",
        "error",
        "-protocol_whitelist",
        if path.starts_with("http://127.0.0.1:") {"http,tcp"} else if path.starts_with("concat:") {"file,subfile,concat"} else if path.starts_with("subfile,") {"file,subfile"} else {"file"},
        "-show_entries",
        "format=start_time,duration,format_name:stream=start_time,codec_type,codec_name,channels,bit_rate,sample_rate,width,height,color_transfer:stream_tags=language,title:stream_disposition=attached_pic:chapter=start_time,end_time:chapter_tags=title",
        "-of",
        "json",
        "-i",
        path,
    ])
    .env("no_proxy","127.0.0.1").kill_on_drop(true);
    tokio::time::timeout(Duration::from_secs(15), cmd.output())
        .await
        .ok()?
        .ok()
}
