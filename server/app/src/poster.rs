//! Local sidecar artwork and imported portraits. Only derived, content-addressed WebP files are public.
use crate::{cache, db, metrics};
use axum::{
    extract::Path,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use std::path::{Path as FilePath, PathBuf};
use tokio::{
    fs,
    io::AsyncReadExt,
    sync::{Mutex, Semaphore},
};

const HD: &str = "1440";
const MAX_BYTES: u64 = 16 * 1024 * 1024;
const PREFIX: &str = "/images/posters/";
static LOCKS: [Mutex<()>; 64] = [const { Mutex::const_new(()) }; 64];
static ENCODERS: Semaphore = Semaphore::const_new(2);
static REQUESTS: Semaphore = Semaphore::const_new(64);

fn original(digest: &str) -> PathBuf {
    db::data().join("shared/metadata/posters").join(digest)
}

fn key(digest: &str, size: &str) -> String {
    if size == HD {
        return format!("{digest}-1440-q90-v1.webp");
    }
    format!("{digest}-{size}-q82-v1.webp")
}

fn parse(name: &str) -> Option<(&str, &str)> {
    let (digest, suffix) = name.split_once('-')?;
    let size = if suffix == "1440-q90-v1.webp" {
        HD
    } else {
        suffix.strip_suffix("-q82-v1.webp").filter(|v| *v != HD)?
    };
    (digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && matches!(size, "240" | "480" | "960" | HD))
    .then_some((digest, size))
}

// Only search inside the work directory. A shared library root may contain unrelated titles.
fn work_directory<'a>(video: &'a str, root: &str) -> Option<&'a FilePath> {
    let root = FilePath::new(root);
    let parent = FilePath::new(video).parent()?;
    if !parent.starts_with(root) || parent == root {
        return None;
    }
    let name = parent.file_name()?.to_str()?.to_ascii_lowercase();
    if (name.starts_with("season ") || name == "extras") && parent.parent()? != root {
        return parent.parent();
    }
    Some(parent)
}

pub async fn backdrop(video: &str, root: &str, claim: &str) -> Option<String> {
    artwork(
        video,
        root,
        claim,
        &["fanart.jpg", "backdrop.jpg", "landscape.jpg"],
        "960",
    )
    .await
}

pub async fn import(video: &str, root: &str, claim: &str) -> Option<String> {
    artwork(video, root, claim, &["poster.jpg", "poster.png"], HD).await
}

pub async fn logo(video: &str, root: &str, claim: &str) -> Option<String> {
    artwork(video, root, claim, &["clearlogo.png", "logo.png"], "480").await
}

pub async fn still(video: &str, claim: &str) -> Option<String> {
    adjacent(video, claim, &["thumb.jpg", "thumb.png"], "480").await
}

async fn adjacent(video: &str, claim: &str, names: &[&str], size: &str) -> Option<String> {
    let path = FilePath::new(video);
    let stem = path.file_stem()?.to_str()?;
    for name in names {
        for separator in [".", "-"] {
            let sidecar = path.with_file_name(format!("{stem}{separator}{name}"));
            if let Some(url) = ingest(&sidecar, claim, size).await {
                return Some(url);
            }
        }
    }
    None
}

async fn artwork(
    video: &str,
    root: &str,
    claim: &str,
    names: &[&str],
    size: &str,
) -> Option<String> {
    if let Some(url) = adjacent(video, claim, names, size).await {
        return Some(url);
    }
    let path = FilePath::new(video);
    let dir = work_directory(video, root)?;
    let parent = path.parent()?;
    for folder in [dir, parent] {
        for name in names {
            if let Some(url) = ingest(&folder.join(name), claim, size).await {
                return Some(url);
            }
        }
        if dir == parent {
            break;
        }
    }
    None
}

async fn ingest(path: &FilePath, claim: &str, size: &str) -> Option<String> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .await
        .ok()?;
    let meta = file.metadata().await.ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES || fs::canonicalize(path).await.ok()? != path {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .await
        .ok()?;
    store(bytes, claim, size).await
}

pub(crate) async fn import_cover(bytes: Vec<u8>, claim: &str) -> Option<String> {
    store(bytes, claim, HD).await
}

async fn dimensions(digest: &str) -> Option<imagesize::ImageSize> {
    let input = original(digest);
    tokio::task::spawn_blocking(move || imagesize::size(input).ok())
        .await
        .ok()?
}

pub(crate) async fn cover_size(url: &str) -> (usize, usize) {
    let Some((digest, _)) = url.strip_prefix(PREFIX).and_then(parse) else {
        return (0, 0);
    };
    dimensions(digest)
        .await
        .map_or((0, 0), |d| (d.width, d.height))
}

pub(crate) async fn cover_width(url: &str) -> usize {
    let (w, h) = cover_size(url).await;
    w.min(h)
}

pub(crate) async fn import_bytes(bytes: Vec<u8>, claim: &str) -> Option<String> {
    store(bytes, claim, "480").await
}

async fn store(bytes: Vec<u8>, claim: &str, size: &str) -> Option<String> {
    if bytes.len() > MAX_BYTES as usize
        || !(bytes.starts_with(b"\xff\xd8\xff")
            || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
            || bytes.starts_with(b"\x89PNG\r\n\x1a\n"))
    {
        return None;
    }
    let dimensions = imagesize::blob_size(&bytes).ok()?;
    let (w, h) = (dimensions.width, dimensions.height);
    if w == 0
        || h == 0
        || w.checked_mul(h)? > 40_000_000
        || h > w.saturating_mul(3)
        || w > h.saturating_mul(3)
    {
        return None;
    }
    let digest = blake3::hash(&bytes).to_hex().to_string();
    let dest = original(&digest);
    if !dest.is_file() {
        let temp = dest.with_extension(claim);
        fs::write(&temp, bytes).await.ok()?;
        fs::rename(temp, dest).await.ok()?;
    }
    render(&digest, size).await?;
    Some(format!("{PREFIX}{}", key(&digest, size)))
}

pub fn is_poster(url: &str) -> bool {
    url.starts_with(PREFIX)
}

async fn render(digest: &str, size: &str) -> Option<Vec<u8>> {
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
    let ok = metrics::tool(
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
        || metrics::tool(
            "cwebp",
            &[
                "-quiet", "-q", quality, "-resize", size, "0", source, "-o", target,
            ],
        )
        .await
        || metrics::tool(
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

#[cfg(test)]
mod tests {
    use super::{key, parse, work_directory};
    use std::path::Path;

    #[test]
    fn keeps_artwork_within_the_work_folder() {
        let root = "/media";
        for path in [
            "/media/show/Season 2/a.mkv",
            "/media/show/a.mkv",
            "/media/show/Extras/a.mp4",
        ] {
            assert_eq!(work_directory(path, root), Some(Path::new("/media/show")));
        }
        assert_eq!(work_directory("/media/file.mp4", root), None);
        assert_eq!(work_directory("/media2/show/file.mp4", root), None);
        assert_eq!(
            work_directory("/media/Season 1/a.mkv", root),
            Some(Path::new("/media/Season 1"))
        );
    }

    #[test]
    fn only_known_variants_are_public() {
        let id = "a".repeat(64);
        for width in ["240", "480", "960", "1440"] {
            assert_eq!(parse(&key(&id, width)), Some((id.as_str(), width)));
        }
        for bad in [
            key("../file", "480"),
            key(&id, "10000"),
            key(&"g".repeat(64), "480"),
            format!("{}.tmp", key(&id, "240")),
        ] {
            assert!(parse(&bad).is_none());
        }
    }
}
