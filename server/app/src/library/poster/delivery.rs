use super::{HD, dimensions, key, original, parse};
use crate::{infrastructure::cache, infrastructure::resources};
use axum::{
    extract::Path,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use tokio::{
    fs,
    sync::{Mutex, Semaphore},
};

static LOCKS: [Mutex<()>; 64] = [const { Mutex::const_new(()) }; 64];
static ENCODERS: Semaphore = Semaphore::const_new(2);
static REQUESTS: Semaphore = Semaphore::const_new(64);

pub(super) async fn render(digest: &str, size: &str) -> Option<Vec<u8>> {
    let output = cache::path().join(key(digest, size));
    if let Ok(bytes) = fs::read(&output).await {
        return Some(bytes);
    }
    let slot = usize::from_str_radix(&digest[..2], 16).ok()? % LOCKS.len();
    let _lock = LOCKS[slot].lock().await;
    if let Ok(bytes) = fs::read(&output).await {
        return Some(bytes);
    }
    let input = original(digest);
    if !input.is_file() {
        return None;
    }
    let _permit = ENCODERS.acquire().await.ok()?;
    let temp = output.with_extension("tmp.webp");
    let _ = fs::remove_file(&temp).await;
    let source = input.to_str()?;
    let target = temp.to_str()?;
    let quality = if size == HD { "90" } else { "82" };
    // Preserve native detail without upscaling small originals.
    let width = if size == HD {
        dimensions(digest).await?.width.min(1440).to_string()
    } else {
        size.to_owned()
    };
    let size = width.as_str();
    let ok = resources::tool(
        "vips",
        &[
            "thumbnail",
            source,
            &format!("{target}[Q={quality}]"),
            size,
            "--height",
            "2880",
        ],
    )
    .await
        || resources::tool(
            "cwebp",
            &[
                "-quiet", "-q", quality, "-resize", size, "0", source, "-o", target,
            ],
        )
        .await
        || resources::tool(
            "ffmpeg",
            &[
                "-nostdin",
                "-v",
                "error",
                "-y",
                "-threads",
                "1",
                "-protocol_whitelist",
                "file",
                "-i",
                source,
                "-frames:v",
                "1",
                "-vf",
                &format!("scale={size}:-2"),
                "-quality",
                quality,
                "-threads",
                "1",
                target,
            ],
        )
        .await;
    if !ok || fs::rename(&temp, &output).await.is_err() {
        let _ = fs::remove_file(temp).await;
        return None;
    }
    fs::read(output).await.ok()
}

pub async fn serve(Path(name): Path<String>, headers: HeaderMap) -> Response {
    let Some((digest, size)) = parse(&name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(_request) = REQUESTS.try_acquire() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let Some(bytes) = render(digest, size).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let tag = format!("W/\"{name}\"");
    let mut response = if headers
        .get(header::IF_NONE_MATCH)
        .is_some_and(|v| v == tag.as_str())
    {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        ([(header::CONTENT_TYPE, "image/webp")], bytes).into_response()
    };
    response
        .headers_mut()
        .insert(header::ETAG, tag.parse().unwrap());
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        "private, max-age=31536000, immutable".parse().unwrap(),
    );
    response
}
