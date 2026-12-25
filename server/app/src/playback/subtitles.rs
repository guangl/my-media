use super::{Http, Session, process};
use crate::telemetry;
use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, write::GzEncoder};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::VecDeque, fmt::Write, io::Write as _, sync::Mutex, time::Duration};
use tokio::{io::AsyncReadExt, sync::Semaphore};

fn rank(label: &str) -> Option<u8> {
    let label = label.to_lowercase();
    if crate::media::captions::chinese(&label) != "yes"
        || [
            "commentary",
            "hearing impaired",
            "hearing_impaired",
            "sdh",
            "解说",
            "解說",
            "听障",
            "聽障",
            "注释",
            "註釋",
        ]
        .iter()
        .any(|tag| label.contains(tag))
    {
        return None;
    }
    let mut words = label.split(|c: char| !c.is_alphanumeric());
    Some(
        if label.contains(['简', '簡'])
            || words
                .clone()
                .any(|s| matches!(s, "chs" | "hans" | "cn" | "sc" | "gb"))
        {
            0
        } else if label.contains('繁')
            || words.any(|s| matches!(s, "cht" | "hant" | "tw" | "tc" | "big5"))
        {
            2
        } else {
            1
        },
    )
}

pub(super) fn automatic(mode: &str, names: &[String], streams: &[Value]) -> String {
    if mode == "off" {
        return "no".into();
    }
    let external = names
        .iter()
        .enumerate()
        .filter_map(|(i, name)| Some((rank(name)?, true, i)));
    let embedded = streams
        .iter()
        .filter(|s| s["codec_type"] == "subtitle")
        .enumerate()
        .filter_map(|(i, s)| {
            if s["disposition"]["hearing_impaired"] == 1
                || s["disposition"]["comment"] == 1
                || !matches!(
                    s["codec_name"].as_str().unwrap_or_default(),
                    "hdmv_pgs_subtitle"
                        | "dvd_subtitle"
                        | "subrip"
                        | "ass"
                        | "ssa"
                        | "webvtt"
                        | "text"
                        | "mov_text"
                )
            {
                return None;
            }
            let tags = &s["tags"];
            let label = format!(
                "{} {}",
                tags["language"].as_str().unwrap_or_default(),
                tags["title"].as_str().unwrap_or_default()
            );
            Some((rank(&label)?, false, i))
        });
    match external.chain(embedded).min_by_key(|entry| entry.0) {
        // Match SessionInfo.sidecarKey. Identical files tie, so the first occurrence wins.
        Some((_, true, i)) => format!(
            "external-0-{}",
            STANDARD.encode(Sha256::digest(names[i].as_bytes()))
        ),
        Some((_, false, i)) => (i + 1).to_string(),
        None => "no".into(),
    }
}

static READERS: Semaphore = Semaphore::const_new(2);
const MAX_BYTES: u64 = 8 * 1024 * 1024;

// Attachment ordinals are relative to all attachments, including cover art.
// Never use the filename stored in the container as a filesystem path.
pub(super) fn font_indices(streams: &[Value]) -> Vec<usize> {
    streams
        .iter()
        .filter(|s| s["codec_type"] == "attachment")
        .enumerate()
        .filter_map(|(i, s)| matches!(s["codec_name"].as_str(), Some("ttf" | "otf")).then_some(i))
        .take(128)
        .collect()
}

#[derive(PartialEq, Eq)]
struct WindowKey {
    path: String,
    version: String,
    canvas: (u32, u32),
    index: usize,
    start: u32,
    gzip: bool,
}

// Access is checked by the playback route before every lookup, including reopens.
static WINDOWS: Mutex<VecDeque<(WindowKey, Bytes)>> = Mutex::new(VecDeque::new());

fn remember(key: WindowKey, data: Bytes) {
    let mut windows = WINDOWS.lock().unwrap();
    windows.retain(|(k, _)| *k != key);
    let mut size = data.len() + windows.iter().map(|(_, b)| b.len()).sum::<usize>();
    while size > 32 << 20 || windows.len() >= 128 {
        let Some((_, old)) = windows.pop_front() else {
            return;
        };
        size -= old.len();
    }
    windows.push_back((key, data));
}

fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|coding| {
            let mut parts = coding.split(';').map(str::trim);
            parts.next().is_some_and(|v| v.eq_ignore_ascii_case("gzip"))
                && parts.all(|p| {
                    p.strip_prefix("q=")
                        .and_then(|q| q.parse::<f32>().ok())
                        .is_some_and(|q| q > 0. && q <= 1.)
                })
        })
}

fn styled_response(bytes: Bytes, gzip: bool) -> Http {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/x-mymedia-ass-png"),
    );
    headers.insert(
        header::VARY,
        header::HeaderValue::from_static("Accept-Encoding"),
    );
    if gzip {
        headers.insert(
            header::CONTENT_ENCODING,
            header::HeaderValue::from_static("gzip"),
        );
    }
    Ok((headers, bytes).into_response())
}

pub(super) async fn deliver(
    session: &Session,
    resource: &str,
    head: bool,
    request: &HeaderMap,
) -> Http {
    let (track, offset) = resource.split_once('-').ok_or(StatusCode::NOT_FOUND)?;
    let index = track.parse::<usize>().map_err(|_| StatusCode::NOT_FOUND)?;
    let codec = session.subtitles.get(index).ok_or(StatusCode::NOT_FOUND)?;
    let start = offset
        .parse::<u32>()
        .ok()
        .filter(|&t| f64::from(t) < session.duration)
        .ok_or(StatusCode::NOT_FOUND)?;
    let styled = matches!(codec.as_str(), "ass" | "ssa");
    let bitmap = match codec.as_str() {
        "hdmv_pgs_subtitle" | "dvd_subtitle" => true,
        "subrip" | "ass" | "ssa" | "webvtt" | "mov_text" | "text" => false,
        _ => return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE),
    };
    let key = if styled {
        let gzip = accepts_gzip(request);
        if head {
            return styled_response(Bytes::new(), gzip);
        }
        let key = WindowKey {
            path: session.path.clone(),
            version: session.fp.clone(),
            canvas: session.canvas,
            index,
            start,
            gzip,
        };
        if let Some((_, bytes)) = WINDOWS.lock().unwrap().iter().find(|(k, _)| *k == key) {
            return styled_response(bytes.clone(), gzip);
        }
        Some(key)
    } else {
        None
    };
    let headers = [(
        header::CONTENT_TYPE,
        if bitmap {
            "application/octet-stream"
        } else {
            "text/vtt; charset=utf-8"
        },
    )];
    if head {
        return Ok((headers, Body::empty()).into_response());
    }
    let _permit = READERS
        .try_acquire()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let _child = telemetry::Counter::enter(&telemetry::CHILDREN);
    let mut cmd = process("ffmpeg");
    if let Some(key) = key {
        match tokio::time::timeout(Duration::from_secs(15), render(session, index, start)).await {
            Ok(Ok(bytes)) => {
                let gzip = key.gzip;
                let bytes = if gzip {
                    tokio::task::spawn_blocking(move || {
                        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
                        encoder.write_all(&bytes)?;
                        encoder.finish()
                    })
                    .await
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                } else {
                    bytes
                };
                let bytes = Bytes::from(bytes);
                remember(key, bytes.clone());
                return styled_response(bytes, gzip);
            }
            Err(_) => return Err(StatusCode::GATEWAY_TIMEOUT),
            // Local FFmpeg builds without libass can still deliver readable text.
            Ok(Err(_)) => {}
        }
    }
    let end = u64::from(start) + 16;
    if !bitmap {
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
        return Ok((headers, text_window(&bytes, start)?).into_response());
    }
    let slice = session.input(&mut cmd, start.into(), end as f64, false);
    cmd.args(["-t", "16"]);
    cmd.args([
        "-filter_complex",
        &format!("[0:s:{index}]fps=2:start_time=0,scale=960:-2,format=rgba"),
        "-frames:v",
        "32",
        "-c:v",
        "png",
        "-threads",
        "1",
        "-f",
        "image2pipe",
    ]);
    let bytes = collect(cmd, Some((session, slice)), MAX_BYTES).await?;
    Ok((headers, bytes).into_response())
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

pub(super) fn text_window(bytes: &[u8], start: u32) -> Result<String, StatusCode> {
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

// Keep subtitle timing, script headers, override tags and embedded fonts.
// Never pass a media filename to the filter parser or render the video itself.
async fn render(session: &Session, index: usize, start: u32) -> Result<Vec<u8>, StatusCode> {
    let dir = tempfile::tempdir().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let fonts = dir.path().join("fonts");
    tokio::fs::create_dir(&fonts)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut extract = process("ffmpeg");
    // Mapping attachments as output streams makes FFmpeg wait for packets that
    // never arrive and scan to EOF. Dump only the font headers at input open.
    for i in &session.fonts {
        extract
            .arg(format!("-dump_attachment:t:{i}"))
            .arg(fonts.join(i.to_string()));
    }
    let slice = session.input(
        &mut extract,
        start.saturating_sub(16).into(),
        f64::from(start) + 16.,
        true,
    );
    extract.args([
        "-to",
        &(u64::from(start) + 16).to_string(),
        "-map",
        &format!("0:s:{index}"),
        "-map_chapters",
        "-1",
        "-c",
        "copy",
        "-avoid_negative_ts",
        "disabled",
        "-f",
        "matroska",
    ]);
    let track = collect(extract, Some((session, slice)), 32 << 20).await?;
    tokio::fs::write(dir.path().join("track.mkv"), track)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let (w, h) = session.canvas;
    let ratio = (w as f64 / h.max(1) as f64).clamp(0.25, 4.);
    let width = (960f64.min(960. * ratio) / 2.).round() as u32 * 2;
    let height = (width as f64 / ratio / 2.).round() as u32 * 2;
    let mut render = process("ffmpeg");
    render.env("XDG_CACHE_HOME", crate::db::data().join("cache")).current_dir(dir.path()).args([
        "-f",
        "lavfi",
        "-i",
        &format!("color=c=black@0:s={width}x{height}:r=8,format=rgba"),
        "-vf",
        &format!("setpts=PTS+{start}/TB,subtitles=track.mkv:fontsdir=fonts:alpha=1,setpts=PTS-STARTPTS"),
    ]);
    styled_png_output(&mut render);
    collect(render, None, MAX_BYTES).await
}

// image2pipe can default to 25 fps after setpts. Keep the 128 frames
// aligned with the client's 16-second window even when cues are sparse.
pub(super) fn styled_png_output(cmd: &mut tokio::process::Command) {
    cmd.args([
        "-r",
        "8",
        "-frames:v",
        "128",
        "-c:v",
        "png",
        "-compression_level",
        "1",
        "-threads",
        "4",
        "-f",
        "image2pipe",
    ]);
}

async fn collect(
    mut cmd: tokio::process::Command,
    source: Option<(&Session, Option<super::matroska::Slice>)>,
    limit: u64,
) -> Result<Vec<u8>, StatusCode> {
    let mut child = cmd
        .arg("pipe:1")
        .spawn()
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    if let Some((session, slice)) = source {
        session.feed(&mut child, slice);
    }
    let read = async {
        let mut bytes = Vec::new();
        child
            .stdout
            .take()
            .unwrap()
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .await?;
        if bytes.len() as u64 > limit || !child.wait().await?.success() {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        Ok::<_, std::io::Error>(bytes)
    };
    let bytes = tokio::time::timeout(Duration::from_secs(15), read)
        .await
        .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    Ok(bytes)
}
