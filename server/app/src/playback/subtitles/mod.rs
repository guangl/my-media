use super::{Http, Session};
use crate::infrastructure::telemetry;
use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
};
use flate2::{Compression, write::GzEncoder};
use media_format_core::Subtitle;
pub(super) use selection::preferences;
#[cfg(test)]
pub(super) use selection::{automatic, timed};
use serde_json::Value;
use std::{collections::VecDeque, io::Write as _, sync::Mutex, time::Duration};
#[cfg(test)]
pub(super) use styled::styled_png_output;
#[cfg(test)]
pub(super) use text::text_window;
use tokio::{io::AsyncReadExt, sync::Semaphore};

mod bitmap;
mod selection;
mod styled;
mod text;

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
    let format = Subtitle::codec(codec).ok_or(StatusCode::UNSUPPORTED_MEDIA_TYPE)?;
    let styled = format == Subtitle::Styled;
    let bitmap = !format.text();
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
    if let Some(key) = key {
        match tokio::time::timeout(
            Duration::from_secs(15),
            styled::render(session, index, start),
        )
        .await
        {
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
    if bitmap {
        Ok((headers, bitmap::render(session, index, start).await?).into_response())
    } else {
        Ok((headers, text::render(session, index, start).await?).into_response())
    }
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
