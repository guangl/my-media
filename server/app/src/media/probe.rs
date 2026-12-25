use super::{bandwidth::Input, discs, files::File};
use crate::resources;
use crate::telemetry;
use regex::Regex;
use serde_json::Value;
use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

pub(crate) const TRANSIENT: &str = "探测失败或超时";
pub(crate) static LANES: LazyLock<usize> = LazyLock::new(|| {
    std::thread::available_parallelism()
        .map_or(1, usize::from)
        .div_ceil(2)
        .clamp(1, 4)
});
static PROBES: LazyLock<tokio::sync::Semaphore> =
    LazyLock::new(|| tokio::sync::Semaphore::new(*LANES));
pub(crate) async fn missing_video_details(path: &str, fingerprint: &str) -> Option<Value> {
    let (version, _) = fingerprint.rsplit_once(':')?;
    let metadata = tokio::fs::metadata(path).await.ok()?;
    if super::version(&metadata) != version {
        return None;
    }
    let file = File {
        path: path.to_owned(),
        version: version.to_owned(),
        bytes: metadata.len(),
    };
    let (problem, _, _, info) = probe(&file, false).await;
    problem.is_empty().then_some(info)
}

pub(crate) async fn probe(f: &File, music: bool) -> (String, String, f64, Value) {
    let quick = f.path.to_ascii_lowercase().ends_with(".mp4");
    let first = attempt(f, music, quick).await;
    if quick && !first.0.is_empty() {
        return attempt(f, music, false).await;
    }
    if first.0 != TRANSIENT {
        return first;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    attempt(f, music, false).await
}

// Type 5 carries optional unregistered user data. A truncated encoder
// annotation alone does not imply a truncated container or video slice.
pub(crate) fn probe_error(stderr: &[u8], video: &str) -> bool {
    static SEI: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\[h264 @ 0x[0-9a-fA-F]+\] SEI type 5 size [0-9]+ truncated at [0-9]+$")
            .unwrap()
    });
    !stderr.is_empty()
        && (video != "h264"
            || String::from_utf8_lossy(stderr)
                .lines()
                .any(|line| !SEI.is_match(line)))
}

pub(crate) fn m2v(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("m2v"))
}

// Raw MPEG video carries a frame rate but no container timeline. ffprobe's
// MPEG parser emits one packet per picture. avg_frame_rate can be a guess.
pub(crate) fn elementary_duration(video: &Value) -> Option<f64> {
    let (num, den) = video["r_frame_rate"].as_str()?.split_once('/')?;
    let packets = video["nb_read_packets"].as_str()?.parse::<u64>().ok()?;
    let seconds =
        packets as f64 * den.parse::<u32>().ok()? as f64 / num.parse::<u32>().ok()? as f64;
    (seconds.is_finite() && seconds > 0.).then_some(seconds)
}

async fn attempt(f: &File, music: bool, quick: bool) -> (String, String, f64, Value) {
    if f.bytes == 0 {
        return ("空文件".into(), String::new(), 0., serde_json::json!({}));
    }
    let Some(out) = inspect_with_budget(&f.path, quick).await else {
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
    let container = v["format"]["format_name"].as_str().unwrap_or("");
    let elementary = !music
        && m2v(&f.path)
        && container == "mpegvideo"
        && matches!(codec("video"), "mpeg1video" | "mpeg2video");
    let duration = v["format"]["duration"]
        .as_str()
        .and_then(|n| n.parse::<f64>().ok())
        .or_else(|| {
            tracks
                .first()
                .filter(|_| elementary)
                .and_then(elementary_duration)
        })
        .unwrap_or_default();
    let issue = if !out.status.success()
        || container.is_empty()
        || probe_error(&out.stderr, codec("video"))
    {
        if discs::image(&f.path)
            && discs::title(&f.path, 1)
                .await
                .is_some_and(|t| t.layout.native.is_some())
        {
            "原盘读取失败，请检查导航组件、解密库、授权材料和盘片完整性"
        } else {
            "容器损坏或文件不完整"
        }
    } else if !music && codec("video").is_empty() {
        "缺少视频轨"
    } else if codec("audio").is_empty() && !elementary {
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
    // Playback builds missing cluster indexes on demand. Rebuilding them
    // here can require thousands of disk seeks per episode on a NAS.
    let mut info = format!(
        "{container} · {} / {} · {duration:.1} 秒",
        codec("video"),
        if elementary {
            "无音轨"
        } else {
            codec("audio")
        }
    );
    let mut dynamic = "";
    if let Some(video) = tracks
        .iter()
        .find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1)
    {
        dynamic = hdr_format(video);
        if dynamic == "PQ" && dynamic_frames(&f.path).await {
            dynamic = "HDR10+";
        }
        if !dynamic.is_empty() {
            info.push_str(" · ");
            info.push_str(dynamic);
        }
    }
    if discs::image(&f.path) {
        info = format!("ISO 主视频 · {info}");
    }
    if music {
        info = format!("{} · {duration:.1} 秒", codec("audio"));
    } else if !subtitles_ok(Path::new(&f.path)) {
        info.push_str(" · 外挂字幕异常")
    }
    if issue.is_empty() && !music && !discs::image(&f.path) {
        persist_probe(&f.path, &f.version, &out.stdout).await;
    }
    (issue.into(), info, duration, {
        let mut info = super::tracks::describe(tracks, duration);
        if !music && issue.is_empty() {
            super::tracks::file_details(&mut info, &v["format"], f.bytes);
        }
        if !dynamic.is_empty() {
            info["hdr"] = Value::from("yes");
            info["range"] = Value::from(dynamic);
        }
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

pub(crate) fn below(seconds: f64, min: u32) -> bool {
    seconds > 0. && seconds < f64::from(min)
}

// The rate-limited reader needs HTTP for seeking, but its input must remain
// a single video. Exclude playlist and manifest demuxers with nested URLs.
pub(crate) fn limit_network_input(cmd: &mut tokio::process::Command) {
    cmd.args(["-format_whitelist", "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,mpegts,mpeg,mpegvideo,flv,asf,asf_o,xmv,h264,hevc,av1,ivf"]);
}

pub(crate) async fn inspect(path: &str) -> Option<std::process::Output> {
    inspect_with_budget(path, false).await
}

async fn inspect_with_budget(path: &str, quick: bool) -> Option<std::process::Output> {
    let _permit = PROBES.acquire().await.unwrap();
    let _child = resources::background_child(false).await;
    telemetry::PROBES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let source;
    let path = if discs::image(path) {
        source = Input::optical(path, discs::title(path, 1).await?.layout.into())
            .await
            .ok()?;
        &source.url
    } else {
        path
    };
    let mut cmd = tokio::process::Command::new("ffprobe");
    if path.starts_with("http://127.0.0.1:") {
        limit_network_input(&mut cmd);
    }
    if m2v(path) {
        cmd.arg("-count_packets");
    }
    if quick {
        // MP4 has a sample table. Avoid reading seconds of payload for FPS estimation.
        cmd.args([
            "-probesize",
            "131072",
            "-analyzeduration",
            "100000",
            "-fpsprobesize",
            "0",
        ]);
    }
    cmd.args([
        "-v",
        "error",
        "-protocol_whitelist",
        if path.starts_with("http://127.0.0.1:") {"http,tcp"} else {"file"},
        "-threads",
        "1",
        "-show_entries",
        "format=start_time,duration,format_name,bit_rate:stream=start_time,avg_frame_rate,r_frame_rate,nb_read_packets,codec_type,codec_name,profile,channels,bit_rate,sample_rate,width,height,color_transfer,codec_tag_string,pix_fmt:stream_side_data=side_data_type,dv_profile,dv_bl_signal_compatibility_id:stream_tags=language,title:stream_disposition=attached_pic,comment,hearing_impaired:chapter=start_time,end_time:chapter_tags=title",
        "-of",
        "json",
        "-i",
        path,
    ])
    .env("no_proxy","127.0.0.1").kill_on_drop(true);
    tokio::time::timeout(
        Duration::from_secs(if m2v(path) { 180 } else { 15 }),
        cmd.output(),
    )
    .await
    .ok()?
    .ok()
}

pub(crate) fn vision_profile(video: &Value) -> Option<u64> {
    video["side_data_list"]
        .as_array()?
        .iter()
        .find_map(|v| v["dv_profile"].as_u64())
}

pub(crate) fn hdr_format(video: &Value) -> &'static str {
    if vision_profile(video).is_some()
        || matches!(video["codec_tag_string"].as_str(), Some("dvhe" | "dvh1"))
    {
        return "Dolby Vision";
    }
    if has_plus(video) {
        return "HDR10+";
    }
    match video["color_transfer"].as_str() {
        Some("smpte2084") => "PQ",
        Some("arib-std-b67") => "HLG",
        _ => "",
    }
}

fn has_plus(frame: &Value) -> bool {
    frame["side_data_list"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["side_data_type"].as_str())
        .any(|v| v.contains("HDR10+") || v.contains("2094-40"))
}

// HEVC may carry ST 2094-40 only in frame SEI. Sample a bounded prefix;
// an inconclusive sample leaves PQ intact rather than claiming static HDR.
async fn dynamic_frames(path: &str) -> bool {
    let _permit = PROBES.acquire().await.unwrap();
    let _child = resources::background_child(false).await;
    let mut cmd = tokio::process::Command::new("ffprobe");
    let source;
    let input = if discs::image(path) {
        let Some(title) = discs::title(path, 1).await else {
            return false;
        };
        let Ok(reader) = Input::optical(path, title.layout.into()).await else {
            return false;
        };
        source = reader;
        limit_network_input(&mut cmd);
        cmd.env("no_proxy", "127.0.0.1");
        source.url.as_str()
    } else {
        path
    };
    cmd.kill_on_drop(true).args([
        "-v",
        "error",
        "-threads",
        "1",
        "-protocol_whitelist",
        if discs::image(path) {
            "http,tcp"
        } else {
            "file"
        },
        "-select_streams",
        "V:0",
        "-read_intervals",
        "%+#8",
        "-show_entries",
        "frame_side_data=side_data_type",
        "-of",
        "json",
        "-i",
        input,
    ]);
    let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(5), cmd.output()).await else {
        return false;
    };
    let Ok(data) = serde_json::from_slice::<Value>(&out.stdout) else {
        return false;
    };
    data["frames"]
        .as_array()
        .is_some_and(|frames| frames.iter().any(has_plus))
}

pub(crate) fn probe_file(path: &str, version: &str) -> std::path::PathBuf {
    let key = blake3::hash(format!("v1\0{path}\0{version}").as_bytes());
    crate::db::data()
        .join("cache/tracks")
        .join(key.to_hex().as_str())
}

pub(crate) async fn persist_probe(path: &str, version: &str, bytes: &[u8]) {
    if bytes.len() > 256 * 1024 {
        return;
    }
    let dest = probe_file(path, version);
    let Some(dir) = dest.parent() else { return };
    if tokio::fs::create_dir_all(dir).await.is_err() {
        return;
    }
    let Ok(temp) = tempfile::NamedTempFile::new_in(dir) else {
        return;
    };
    if tokio::fs::write(temp.path(), bytes).await.is_ok() {
        let _ = temp.persist(dest);
    }
}
