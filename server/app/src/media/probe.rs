use super::{bandwidth::Input, discs, files::File, hls};
use crate::resources;
use crate::telemetry;
use media_format_core::{Container, Subtitle};
use media_probe_core::{elementary_duration, has_plus, hdr_format, probe_error};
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

async fn attempt(f: &File, music: bool, quick: bool) -> (String, String, f64, Value) {
    if f.bytes == 0 {
        return ("空文件".into(), String::new(), 0., serde_json::json!({}));
    }
    let Some(out) = inspect_with_budget(&f.path, quick).await else {
        let reason = if hls::manifest(&f.path) {
            "无法读取本地 HLS 点播清单或分片"
        } else if discs::image(&f.path) {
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
    let hint = Container::path(&f.path);
    let elementary = !music && hint.elementary() && hint.detected(Some(container)) == hint;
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
    } else if codec("audio").is_empty() && !elementary && !hls::manifest(&f.path) {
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
        if dynamic == "PQ" && !hls::manifest(&f.path) && dynamic_frames(&f.path).await {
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
        let mut info = media_probe_core::tracks::describe(tracks, duration);
        if !music && issue.is_empty() {
            media_probe_core::tracks::file_details(&mut info, &v["format"], f.bytes);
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
    for ext in Subtitle::TEXT_EXTENSIONS {
        let p = path.with_extension(ext);
        if !p.symlink_metadata().is_ok_and(|m| m.is_file()) {
            continue;
        }
        let Ok(file) = std::fs::File::open(&p) else {
            return false;
        };
        let mut data = vec![];
        if file.take(262144).read_to_end(&mut data).is_err() {
            return false;
        }
        let s = String::from_utf8_lossy(&data);
        if !s.contains(if Subtitle::path(&p) == Some(Subtitle::Styled) {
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
    let playlist = if hls::manifest(path) {
        Some(hls::Playlist::open(path).await?)
    } else {
        None
    };
    let path = if let Some(list) = &playlist {
        &list.init.as_ref().unwrap_or(&list.segments[0]).path
    } else if discs::image(path) {
        source = Input::optical(path, discs::title(path, 1).await?.layout.into())
            .await
            .ok()?;
        &source.url
    } else {
        path
    };
    let mut cmd = tokio::process::Command::new("ffprobe");
    if playlist.is_some() || path.starts_with("http://127.0.0.1:") {
        limit_network_input(&mut cmd);
    }
    if Container::path(path).elementary() {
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
        "format=start_time,duration,format_name,bit_rate:stream=start_time,avg_frame_rate,r_frame_rate,nb_read_packets,codec_type,codec_name,profile,channels,bit_rate,sample_rate,width,height,color_transfer,codec_tag_string,pix_fmt:stream_side_data=side_data_type,dv_profile,dv_bl_signal_compatibility_id:stream_tags=language,title:stream_disposition=attached_pic,comment,forced,hearing_impaired:chapter=start_time,end_time:chapter_tags=title",
        "-of",
        "json",
        "-i",
        path,
    ])
    .env("no_proxy","127.0.0.1").kill_on_drop(true);
    let mut output = tokio::time::timeout(
        Duration::from_secs(if Container::path(path).elementary() {
            180
        } else {
            15
        }),
        cmd.output(),
    )
    .await
    .ok()?
    .ok()?;
    if matches!(Container::path(path), Container::Avc | Container::Hevc) && output.status.success()
    {
        let mut info: Value = serde_json::from_slice(&output.stdout).ok()?;
        if matches!(
            info["format"]["format_name"].as_str(),
            Some("h264" | "hevc")
        ) && let Some(rate) = picture_rate(path).await
        {
            info["streams"][0]["r_frame_rate"] = Value::String(rate);
            output.stdout = serde_json::to_vec(&info).ok()?;
        }
    }
    if let Some(list) = playlist {
        let mut info: Value = serde_json::from_slice(&output.stdout).ok()?;
        info["format"] = serde_json::json!({"format_name":"hls","duration":list.duration.to_string(),
            "bit_rate":((list.bytes as f64 * 8. / list.duration) as u64).to_string()});
        output.stdout = serde_json::to_vec(&info).ok()?;
    }
    Some(output)
}

// H.264 can report a field rate as r_frame_rate and a guessed avg_frame_rate.
// Sample one packet separately so counting a feature never buffers all packets.
async fn picture_rate(path: &str) -> Option<String> {
    let mut cmd = tokio::process::Command::new("ffprobe");
    cmd.kill_on_drop(true).args([
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        "h264,hevc",
        "-read_intervals",
        "%+#1",
        "-show_entries",
        "packet=duration:stream=time_base",
        "-of",
        "json",
        "-i",
        path,
    ]);
    let out = tokio::time::timeout(Duration::from_secs(5), cmd.output())
        .await
        .ok()?
        .ok()?;
    let sample: Value = serde_json::from_slice(&out.stdout).ok()?;
    let ticks = sample["packets"][0]["duration"].as_u64()?;
    let (num, den) = sample["streams"][0]["time_base"]
        .as_str()?
        .split_once('/')?;
    let scale = ticks.checked_mul(num.parse().ok()?)?;
    (scale > 0 && den.parse::<u64>().ok()? > 0).then(|| format!("{den}/{scale}"))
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
