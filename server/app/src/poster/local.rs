use super::{HD, MAX_BYTES, store};
use std::path::Path as FilePath;
use tokio::{fs, io::AsyncReadExt};

// Only search inside the work directory. A shared library root may contain unrelated titles.
pub(super) fn work_directory<'a>(video: &'a str, root: &str) -> Option<&'a FilePath> {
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
