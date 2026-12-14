use super::{Http, PREVIEWS, Session, collect, process};
use crate::metrics;
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use std::time::Duration;
use tokio::sync::Semaphore;

static FULL_SIZE: Semaphore = Semaphore::const_new(1);

pub(super) async fn frame(s: &Session, key: &str, head: bool) -> Http {
    let (time, thumb) = if let Some(value) = key
        .strip_prefix("mark-")
        .and_then(|v| v.strip_suffix(".jpg"))
    {
        (value, true)
    } else if let Some(value) = key
        .strip_prefix("frame-")
        .and_then(|v| v.strip_suffix(".png"))
    {
        (value, false)
    } else {
        return Err(StatusCode::NOT_FOUND);
    };
    let seconds = f64::from(time.parse::<u32>().map_err(|_| StatusCode::NOT_FOUND)?) / 1000.;
    if seconds >= s.duration {
        return Err(StatusCode::NOT_FOUND);
    }
    let (width, height) = s.canvas;
    if width == 0
        || height == 0
        || width.max(height) > 8192
        || width.saturating_mul(height) > 36_000_000
    {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let headers = [(
        header::CONTENT_TYPE,
        if thumb { "image/jpeg" } else { "image/png" },
    )];
    if head {
        return Ok(headers.into_response());
    }
    // Independent thumbnail requests must not cancel one another or supersede a scrub.
    let slots = if thumb { &PREVIEWS } else { &FULL_SIZE };
    let _slot = tokio::time::timeout(Duration::from_secs(6), slots.acquire())
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .unwrap();
    let _guard = metrics::Counter::enter(&metrics::CHILDREN);
    let mut cmd = process("ffmpeg");
    cmd.args([
        "-threads",
        "1",
        "-filter_threads",
        "1",
        "-ss",
        &seconds.to_string(),
        "-i",
        &s.path,
        "-map",
        "0:v:0",
        "-frames:v",
        "1",
        "-threads",
        "1",
    ]);
    let mut filters = Vec::new();
    if s.hdr {
        filters.push("zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv444p");
    }
    if thumb {
        filters.push("scale=320:-2");
    }
    if !filters.is_empty() {
        cmd.args(["-vf", &filters.join(",")]);
    }
    cmd.args([
        "-c:v",
        if thumb { "mjpeg" } else { "png" },
        "-f",
        "image2pipe",
    ]);
    let bytes = collect(cmd, None, if thumb { 2 << 20 } else { 128 << 20 }).await?;
    if bytes.is_empty() {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok((headers, bytes).into_response())
}
