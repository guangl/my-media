use super::{Http, Session};
use axum::{
    http::{StatusCode, header},
    response::IntoResponse,
};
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
    let Ok(mut files) = fs::read_dir(parent).await else {
        return result;
    };
    while let Ok(Some(entry)) = files.next_entry().await {
        let file = entry.path();
        let Some(suffix) = file
            .file_name()
            .and_then(|v| v.to_str())
            .and_then(|v| v.strip_prefix(stem))
            .and_then(|v| v.strip_prefix('.'))
        else {
            continue;
        };
        if !matches!(
            suffix
                .rsplit('.')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str(),
            "srt" | "vtt" | "ass" | "ssa"
        ) || !entry.file_type().await.is_ok_and(|kind| kind.is_file())
        {
            continue;
        }
        result.push(file);
        if result.len() == 32 {
            break;
        }
    }
    result.sort();
    result
}

pub(super) async fn deliver(session: &Session, key: &str, head: bool) -> Http {
    let path = key
        .parse::<usize>()
        .ok()
        .and_then(|i| session.sidecars.get(i))
        .ok_or(StatusCode::NOT_FOUND)?;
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
