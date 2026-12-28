use super::{
    Http, SESSIONS, Session, downloads,
    hls::{playlist, segment},
    now_valid, process, subtitles,
};
use crate::{
    infrastructure::resources::prioritize_playback, infrastructure::telemetry,
    media::range::original,
};
use axum::{
    extract::{Path, Request},
    http::{Method, StatusCode, header},
    response::IntoResponse,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

pub(super) static PREVIEWS: Semaphore = Semaphore::const_new(2);
pub async fn deliver(Path((token, resource)): Path<(String, String)>, req: Request) -> Http {
    let (session, transfer) = {
        let mut entries = SESSIONS.lock().unwrap();
        let entry = entries.get_mut(&token).ok_or(StatusCode::NOT_FOUND)?;
        if entry.activity().elapsed() > Duration::from_secs(14400) {
            return Err(StatusCode::GONE);
        }
        entry.last = Instant::now();
        (entry.session.clone(), entry.transfer.clone())
    };
    if !now_valid(&session.path, &session.fp) {
        return Err(StatusCode::GONE);
    }
    let head = req.method() == Method::HEAD;
    if resource == "speed-test" {
        // Share one immutable payload. Probes must not inflate per-movie transfer statistics.
        static PAYLOAD: &[u8] = &[0_u8; 4 * 1024 * 1024];
        let bytes = if head { &[][..] } else { PAYLOAD };
        return Ok((
            [
                (header::CACHE_CONTROL, "private, no-store, no-transform"),
                (header::CONTENT_TYPE, "application/octet-stream"),
                (header::CONTENT_ENCODING, "identity"),
                (header::CONTENT_LENGTH, "4194304"),
            ],
            bytes,
        )
            .into_response());
    }
    let mut download = (session.download && !head).then(downloads::Turn::default);
    if let Some(turn) = &mut download {
        // A download session can issue many separate Range requests.
        turn.wait().await;
    }
    if !head
        && !session.download
        && (resource == "original" || resource.ends_with(".m4s") || resource.ends_with(".ts"))
    {
        prioritize_playback();
    }
    let mut reply = match resource.as_str() {
        _ if let Some(playlist) = &session.playlist
            && !resource.starts_with("sidecar-") =>
        {
            local_hls(playlist, &resource, req).await?
        }
        _ if let Some(key) = resource.strip_prefix("sidecar-") => {
            downloads::deliver(&session, key, head).await?
        }
        _ if let Some(key) = resource.strip_prefix("sub-") => {
            subtitles::deliver(&session, key, head, req.headers()).await?
        }
        _ if let Some(key) = resource.strip_prefix("audio-") => {
            let track = key
                .parse::<usize>()
                .ok()
                .and_then(|i| session.companions.get(i))
                .ok_or(StatusCode::NOT_FOUND)?;
            if !track.valid() {
                return Err(StatusCode::GONE);
            }
            original(&track.path, &track.fingerprint, None, req).await?
        }
        "compatible.mp4" if let Some((file, tag)) = &session.assets.video => {
            original(file, tag, None, req).await?
        }
        "original" if session.mode == "direct" && session.assets.video.is_none() => {
            let mut response =
                original(&session.path, &session.fp, session.disc.as_deref(), req).await?;
            if response.status().is_success() {
                response.headers_mut().insert(
                    header::CONTENT_TYPE,
                    axum::http::HeaderValue::from_static(session.container.mime()),
                );
            }
            response
        }
        "index.m3u8" if !session.points.is_empty() => playlist(&session),
        "init.mp4" if session.fmp4 => segment(session, 0, head, true).await?,
        _ if let Some(index) = resource
            .strip_suffix(if session.fmp4 { ".m4s" } else { ".ts" })
            .and_then(|v| v.parse().ok()) =>
        {
            segment(session, index, head, false).await?
        }
        _ if let Some(time) = resource
            .strip_suffix(".jpg")
            .and_then(|v| v.parse::<u32>().ok()) =>
        {
            preview(session, time).await?
        }
        _ => return Err(StatusCode::NOT_FOUND),
    };
    reply.headers_mut().insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("private, no-store"),
    );
    if !head {
        reply = reply.map(|body| {
            let body = match download {
                Some(turn) => turn.pace(body),
                None => body,
            };
            transfer.track(body)
        });
    }
    Ok(reply)
}

async fn local_hls(list: &crate::media::hls::Playlist, resource: &str, req: Request) -> Http {
    if resource == "index.m3u8" {
        return Ok((
            [(header::CONTENT_TYPE, "application/vnd.apple.mpegurl")],
            list.body.clone(),
        )
            .into_response());
    }
    let part = list.resource(resource).ok_or(StatusCode::NOT_FOUND)?;
    let mut response = original(&part.path, &format!("{}:", part.version), None, req).await?;
    if response.status().is_success() && !resource.ends_with(".ts") {
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            axum::http::HeaderValue::from_static("video/mp4"),
        );
    }
    Ok(response)
}

pub(super) async fn preview(s: Arc<Session>, seconds: u32) -> Http {
    let seq = s.preview.fetch_add(1, Relaxed) + 1;
    let _slot = PREVIEWS.acquire().await.unwrap();
    if AtomicU64::load(&s.preview, Relaxed) != seq {
        return Err(StatusCode::CONFLICT);
    }
    let _guard = telemetry::Counter::enter(&telemetry::CHILDREN);
    let mut cmd = process("ffmpeg");
    cmd.args(["-threads", "1"]);
    if s.clusters.is_some() {
        cmd.args(["-skip_frame", "nokey"]);
    }
    let slice = s.input(&mut cmd, seconds.into(), f64::from(seconds) + 1., false);
    let mut child = cmd
        .args([
            "-frames:v",
            "1",
            "-vf",
            "setpts=PTS-STARTPTS,scale=320:-2",
            "-f",
            "image2pipe",
            "-c:v",
            "mjpeg",
            "pipe:1",
        ])
        .spawn()
        .map_err(|_| StatusCode::NOT_FOUND)?;
    s.feed(&mut child, slice);
    let out = tokio::time::timeout(Duration::from_secs(6), child.wait_with_output()).await;
    if let Ok(Ok(v)) = out
        && v.status.success()
        && !v.stdout.is_empty()
        && AtomicU64::load(&s.preview, Relaxed) == seq
    {
        return Ok(([(header::CONTENT_TYPE, "image/jpeg")], v.stdout).into_response());
    }
    Err(StatusCode::NOT_FOUND)
}
