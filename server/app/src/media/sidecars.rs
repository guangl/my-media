//! Discover text and bitmap subtitles shared by playback and background inspection.
use super::{captions, video_extension};
use media_format_core::Subtitle;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};
use tokio::fs;

pub(crate) const MAX_BYTES: u64 = 8 * 1024 * 1024;

// Resolve sibling files on the server. Clients only receive session-local indices.
pub(crate) async fn discover(video: &str, file_id: &str) -> Vec<PathBuf> {
    available(video, file_id, false).await
}

fn is_index(path: &Path) -> bool {
    Subtitle::path(path) == Some(Subtitle::Index)
}

pub(crate) async fn pair(path: &Path) -> Option<PathBuf> {
    if !is_index(path) {
        return None;
    }
    for ext in ["sub", "SUB"] {
        let data = path.with_extension(ext);
        if fs::symlink_metadata(&data)
            .await
            .is_ok_and(|m| m.is_file() && (1..=128 * 1024 * 1024).contains(&m.len()))
        {
            return Some(data);
        }
    }
    None
}

pub(crate) async fn available(video: &str, file_id: &str, bitmap: bool) -> Vec<PathBuf> {
    let path = Path::new(video);
    let mut result = Vec::new();
    let (Some(parent), Some(stem)) = (path.parent(), path.file_stem().and_then(|v| v.to_str()))
    else {
        return result;
    };
    let mut longer = HashSet::new();
    let managed =
        captions::managed_root(false).and_then(|root| captions::managed_dir(&root, file_id, false));
    let mut dirs = vec![parent.to_owned()];
    dirs.extend(managed.iter().cloned());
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
            if managed.as_ref() != Some(&dir)
                && !name.strip_prefix(stem).is_some_and(|v| v.starts_with('.'))
            {
                continue;
            }
            if dir == parent
                && let Some((other, ext)) = name.rsplit_once('.')
                && other.len() > stem.len()
                && video_extension(&ext.to_ascii_lowercase())
            {
                longer.insert(other.to_owned());
            }
            let standalone = bitmap
                && matches!(
                    Subtitle::path(&file),
                    Some(Subtitle::Pgs | Subtitle::Matroska)
                );
            if !(captions::supported(&file)
                || standalone
                || (bitmap && pair(&file).await.is_some()))
            {
                continue;
            }
            if entry.metadata().await.is_ok_and(|m| {
                (1..=if standalone {
                    128 * 1024 * 1024
                } else {
                    MAX_BYTES
                })
                    .contains(&m.len())
            }) {
                result.push(file);
            }
        }
    }
    // Match the longest sibling video stem, just as the scanner does.
    result.retain(|file| {
        file.parent() == managed.as_deref() || !captions::belongs_to_sibling(file, &longer)
    });
    result.sort_by(|a, b| {
        (a.parent() != managed.as_deref(), a).cmp(&(b.parent() != managed.as_deref(), b))
    });
    result.truncate(32);
    result
}
