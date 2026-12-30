use super::{
    bandwidth::{Input, Source},
    discs,
    files::File,
    hls, inspector,
};
use crate::infrastructure::resources;
use crate::infrastructure::telemetry;
use media_format_core::{Container, Subtitle};
use media_probe_core::report;
use serde_json::Value;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

pub(crate) use media_probe_core::report::{TRANSIENT, below};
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
    let quick = report::quick_probe(&f.path);
    let first = attempt(f, music, quick).await;
    let Some(delay) = report::retry_probe(quick, &first.0) else {
        return first;
    };
    if !delay.is_zero() {
        tokio::time::sleep(delay).await;
    }
    attempt(f, music, false).await
}

async fn attempt(f: &File, music: bool, quick: bool) -> (String, String, f64, Value) {
    if let Some(problem) = report::file_problem(f.bytes) {
        return (problem.into(), String::new(), 0., serde_json::json!({}));
    }
    let Some(out) = inspect_with_budget(Source::File(&f.path), quick).await else {
        let reason = report::unreadable(hls::manifest(&f.path), discs::image(&f.path));
        return (reason.into(), String::new(), 0., serde_json::json!({}));
    };
    let data: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let hint = Container::path(&f.path);
    let manifest = hls::manifest(&f.path);
    let disc_image = discs::image(&f.path);
    let options = report::Options {
        failed: !out.status.success(),
        elementary: !music
            && hint.elementary()
            && hint.detected(data["format"]["format_name"].as_str()) == hint,
        music,
        manifest,
        disc_image,
        file_bytes: f.bytes,
        invalid_subtitles: !music && !subtitles_ok(Path::new(&f.path)),
        hdr10_plus: report::sample_dynamic(&data, manifest) && dynamic_frames(&f.path).await,
    };
    let mut result = match inspector::inspect(&data, &out.stderr, options).await {
        Ok(report) => report,
        Err(reason) => {
            tracing::warn!(reason, "媒体检测服务暂不可用");
            return (TRANSIENT.into(), String::new(), 0., serde_json::json!({}));
        }
    };
    if result.check_disc(disc_image)
        && discs::title(&f.path, 1)
            .await
            .is_some_and(|t| t.layout.native.is_some())
    {
        result.native_failure();
    }
    // Playback builds missing cluster indexes on demand. Rebuilding them
    // here can require thousands of disk seeks per episode on a NAS.
    if result.issue.is_empty() && !music && !disc_image {
        persist_probe(&f.path, &f.version, &out.stdout).await;
    }
    (
        result.issue,
        result.summary,
        result.duration,
        result.details,
    )
}

fn subtitles_ok(path: &Path) -> bool {
    for ext in Subtitle::TEXT_EXTENSIONS {
        let p = path.with_extension(ext);
        let Ok(meta) = p.symlink_metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Ok(file) = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&p)
        else {
            return false;
        };
        let mut data = vec![];
        if !file
            .metadata()
            .is_ok_and(|m| m.is_file() && super::version(&m) == super::version(&meta))
            || file.take(262144).read_to_end(&mut data).is_err()
        {
            return false;
        }
        if !media_probe_core::subtitle_header(&data, Subtitle::path(&p) == Some(Subtitle::Styled)) {
            return false;
        }
    }
    true
}

// The rate-limited reader needs HTTP for seeking, but its input must remain
// a single video. Exclude playlist and manifest demuxers with nested URLs.
pub(crate) fn limit_network_input(cmd: &mut tokio::process::Command) {
    cmd.args(["-format_whitelist", "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,mpegts,mpeg,mpegvideo,flv,asf,asf_o,xmv,h264,hevc,av1,ivf"]);
}

pub(crate) async fn inspect(path: &str) -> Option<std::process::Output> {
    inspect_source(Source::File(path)).await
}

pub(crate) async fn inspect_source(source: Source<'_>) -> Option<std::process::Output> {
    inspect_with_budget(source, false).await
}

async fn inspect_with_budget(input: Source<'_>, quick: bool) -> Option<std::process::Output> {
    let path = input.path();
    let _permit = PROBES.acquire().await.unwrap();
    let _child = resources::background_child(false).await;
    telemetry::PROBES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let source;
    let playlist = if hls::manifest(path) {
        Some(hls::Playlist::open(path).await?)
    } else {
        None
    };
    let input = if let Some(list) = &playlist {
        Source::File(&list.init.as_ref().unwrap_or(&list.segments[0]).path)
    } else if discs::image(path) {
        source = Input::optical(path, discs::title(path, 1).await?.layout.into())
            .await
            .ok()?;
        Source::Reader(&source)
    } else {
        input
    };
    let path = input.path();
    let mut cmd = tokio::process::Command::new("ffprobe");
    if playlist.is_some() || matches!(input, Source::Reader(_)) {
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
        if matches!(input, Source::Reader(_)) {"http,tcp"} else {"file"},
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
        if media_probe_core::raw_picture_stream(&info)
            && let Some(rate) = picture_rate(path).await
        {
            info["streams"][0]["r_frame_rate"] = Value::String(rate);
            output.stdout = serde_json::to_vec(&info).ok()?;
        }
    }
    if let Some(list) = playlist {
        let mut info: Value = serde_json::from_slice(&output.stdout).ok()?;
        info["format"] = media_probe_core::hls_format(list.duration, list.bytes);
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
    media_probe_core::picture_rate(&sample)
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
        Source::Reader(&source).path()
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
    media_probe_core::has_dynamic_frames(&data)
}

pub(crate) fn probe_file(path: &str, version: &str) -> std::path::PathBuf {
    let key = blake3::hash(format!("v1\0{path}\0{version}").as_bytes());
    crate::infrastructure::db::data()
        .join("cache/tracks")
        .join(key.to_hex().as_str())
}

// Earlier probe files lacked the forced flag. Refresh only affected files
// on playback instead of invalidating the entire library cache.
pub(crate) fn usable_probe(info: &Value) -> bool {
    info["format"]["format_name"].is_string()
        && info["streams"].as_array().is_some_and(|streams| {
            streams.iter().all(|stream| {
                stream["codec_type"] != "subtitle" || stream["disposition"]["forced"].is_number()
            })
        })
}

pub(crate) async fn cached_tracks(path: &str, version: &str) -> Option<(Value, Vec<u8>)> {
    let (info, bytes) = read_tracks(path, version).await?;
    usable_probe(&info).then_some((info, bytes))
}

async fn read_tracks(path: &str, version: &str) -> Option<(Value, Vec<u8>)> {
    let bytes = tokio::fs::read(probe_file(path, version)).await.ok()?;
    let info = serde_json::from_slice(&bytes).ok()?;
    Some((info, bytes))
}

// Only the embedded track list is interchangeable between the scan and
// playback probes. Diagnostics still require a fresh full inspection.
pub(crate) async fn embedded_tracks(path: &str, fingerprint: &str) -> Option<Value> {
    if !discs::image(path)
        && !hls::manifest(path)
        && !Container::path(path).elementary()
        && let Some((version, _)) = fingerprint.rsplit_once(':')
        && let Some((info, _)) = read_tracks(path, version).await
        && complete_tracks(&info)
        && super::same(path, fingerprint)
    {
        return Some(info);
    }
    let probe = inspect(path).await.filter(|p| p.status.success())?;
    serde_json::from_slice(&probe.stdout).ok()
}

// Subtitle selection needs the stream order and all ranking flags, even on
// older scans that did not record the container name required by playback.
pub(super) fn complete_tracks(info: &Value) -> bool {
    info["streams"].as_array().is_some_and(|streams| {
        streams.iter().any(|s| s["codec_type"] == "video")
            && streams.iter().all(|s| {
                s["codec_type"].is_string()
                    && (s["codec_type"] != "subtitle"
                        || (s["codec_name"].is_string()
                            && s["disposition"]["comment"].is_number()
                            && s["disposition"]["hearing_impaired"].is_number()
                            && s["disposition"]["forced"].is_number()))
            })
    })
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
