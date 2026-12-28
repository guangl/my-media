//! Local sidecar artwork and imported portraits. Only derived, content-addressed WebP files are public.
use crate::infrastructure::db;
use delivery::render;
pub use delivery::serve;
pub use local::{backdrop, import, logo, still};
use std::path::PathBuf;
use tokio::fs;

mod delivery;
mod local;

const HD: &str = "1440";
const MAX_BYTES: u64 = 16 * 1024 * 1024;
const PREFIX: &str = "/images/posters/";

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

#[cfg(test)]
#[path = "../../../../tests/app/library/poster/tests.rs"]
mod tests;
