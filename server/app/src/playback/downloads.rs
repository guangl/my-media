use super::{Http, Session};
use crate::scanner::{captions, video_extension};
use axum::{
    http::{StatusCode, header},
    response::IntoResponse,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use tokio::{fs, io::AsyncReadExt};

const MAX_BYTES: u64 = 8 * 1024 * 1024;

// Resolve sibling files on the server. Clients only receive session-local indices.
pub(super) async fn discover(video: &str) -> Vec<PathBuf> {
    let path = Path::new(video);
    let mut result = Vec::new();
    let (Some(parent), Some(stem)) = (path.parent(), path.file_stem().and_then(|v| v.to_str()))
    else {
        return result;
    };
    let mut longer = HashSet::new();
    let mut dirs = vec![parent.to_owned()];
    while let Some(dir) = dirs.pop() {
        let Ok(mut files) = fs::read_dir(&dir).await else {
            continue;
        };
        while let Ok(Some(entry)) = files.next_entry().await {
            let file = entry.path();
            let Ok(kind) = entry.file_type().await else {
                continue;
            };
            if dir == parent && kind.is_dir() && captions::folder(&file) {
                dirs.push(file);
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let Some(name) = file.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !name.strip_prefix(stem).is_some_and(|v| v.starts_with('.')) {
                continue;
            }
            if dir == parent
                && let Some((other, ext)) = name.rsplit_once('.')
                && other.len() > stem.len()
                && video_extension(&ext.to_ascii_lowercase())
            {
                longer.insert(other.to_owned());
            }
            if !captions::supported(&file) {
                continue;
            }
            if entry
                .metadata()
                .await
                .is_ok_and(|m| (1..=MAX_BYTES).contains(&m.len()))
            {
                result.push(file);
            }
        }
    }
    // Match the longest sibling video stem, just as the scanner does.
    result.retain(|file| !captions::belongs_to_sibling(file, &longer));
    result.sort();
    result.truncate(32);
    result
}

pub(super) async fn deliver(session: &Session, key: &str, head: bool) -> Http {
    let path = key
        .parse::<usize>()
        .ok()
        .and_then(|i| session.sidecars.get(i))
        .ok_or(StatusCode::NOT_FOUND)?;
    if !fs::canonicalize(path).await.is_ok_and(|v| v == *path) {
        return Err(StatusCode::GONE);
    }
    let meta = fs::symlink_metadata(path)
        .await
        .map_err(|_| StatusCode::GONE)?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err(StatusCode::GONE);
    }
    let mut bytes = Vec::new();
    if !head {
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = options.open(path).await.map_err(|_| StatusCode::GONE)?;
        if !file
            .metadata()
            .await
            .map_err(|_| StatusCode::GONE)?
            .is_file()
        {
            return Err(StatusCode::GONE);
        }
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| StatusCode::GONE)?;
        if bytes.len() as u64 != meta.len() {
            return Err(StatusCode::GONE);
        }
    }
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response())
}
