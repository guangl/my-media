use super::{Http, Session, metrics, process};
use axum::{
    body::Body,
    http::{StatusCode, header},
    response::IntoResponse,
};
use std::time::Duration;
use tokio::{io::AsyncReadExt, sync::Semaphore};

static READERS: Semaphore = Semaphore::const_new(2);
const MAX_BYTES: u64 = 8 * 1024 * 1024;

pub(super) async fn deliver(session: &Session, resource: &str, head: bool) -> Http {
    let (track, offset) = resource.split_once('-').ok_or(StatusCode::NOT_FOUND)?;
    let index = track.parse::<usize>().map_err(|_| StatusCode::NOT_FOUND)?;
    let codec = session.subtitles.get(index).ok_or(StatusCode::NOT_FOUND)?;
    let start = offset
        .parse::<u32>()
        .ok()
        .filter(|&t| f64::from(t) < session.duration)
        .ok_or(StatusCode::NOT_FOUND)?;
    let bitmap = match codec.as_str() {
        "hdmv_pgs_subtitle" | "dvd_subtitle" => true,
        "subrip" | "ass" | "ssa" | "webvtt" | "mov_text" | "text" => false,
        _ => return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE),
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
    let _child = metrics::Counter::enter(&metrics::CHILDREN);
    let mut cmd = process("ffmpeg");
    // Seek independently from the video. Only subtitles are decoded. A window
    // contains WebVTT or at most 32 transparent PNG frames, two per second.
    cmd.args(["-ss", &start.to_string(), "-i", &session.path, "-t", "16"]);
    if bitmap {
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
    } else {
        cmd.args(["-map", &format!("0:s:{index}"), "-f", "webvtt"]);
    }
    let mut child = cmd
        .arg("pipe:1")
        .spawn()
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    let read = async {
        let mut bytes = Vec::new();
        child
            .stdout
            .take()
            .unwrap()
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .await?;
        if bytes.len() as u64 > MAX_BYTES || !child.wait().await?.success() {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        Ok::<_, std::io::Error>(bytes)
    };
    let bytes = tokio::time::timeout(Duration::from_secs(15), read)
        .await
        .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    Ok((headers, bytes).into_response())
}
