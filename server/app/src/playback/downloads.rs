use super::{Http, INTERACTIVE_UNTIL, INTERACTIVE_WINDOW, Session};
use crate::scanner::{captions, video_extension};
use axum::{
    body::{Body, BodyDataStream, Bytes},
    http::{StatusCode, header},
    response::IntoResponse,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant};
use tokio::{fs, io::AsyncReadExt};
use tokio_stream::{Stream, StreamExt};
use tokio_util::io::ReaderStream;

pub(super) const SMOOTH_FOR: Duration = Duration::from_secs(3);
const SLICE: usize = 16 * 1024;
const BYTES_PER_SECOND: u32 = 1024 * 1024;

// Split only the current buffer. No producer task or queue can read ahead
// when the client is slow, and idle downloads keep their original chunks.
struct Chunks {
    body: BodyDataStream,
    pending: Bytes,
}

impl Stream for Chunks {
    type Item = Result<(Bytes, Instant), axum::Error>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.pending.is_empty() {
            self.pending = match ready!(Pin::new(&mut self.body).poll_next(cx)) {
                Some(Ok(bytes)) => bytes,
                Some(Err(err)) => return Poll::Ready(Some(Err(err))),
                None => return Poll::Ready(None),
            };
        }
        let until = *INTERACTIVE_UNTIL.lock().unwrap();
        let bytes = if Instant::now() < until + SMOOTH_FOR && self.pending.len() > SLICE {
            self.pending.split_to(SLICE)
        } else {
            std::mem::take(&mut self.pending)
        };
        Poll::Ready(Some(Ok((bytes, until))))
    }
}

// Each response carries its own deadline across the initial open and the
// subsequent body polls. Renewed seeks cannot postpone an in-flight chunk.
#[derive(Default)]
pub(super) struct Turn {
    protected_until: Option<Instant>,
    next_send: Option<Instant>,
}

impl Turn {
    pub(super) fn reserve(&mut self, now: Instant, until: Instant) -> Duration {
        if self.protected_until.is_some_and(|end| now < end) {
            return Duration::ZERO;
        }
        let delay = until.saturating_duration_since(now).min(INTERACTIVE_WINDOW);
        if !delay.is_zero() {
            // Leave a full window for progress even during continuous scrubbing.
            self.protected_until = Some(now + delay + INTERACTIVE_WINDOW);
        }
        delay
    }

    pub(super) fn wait(&mut self) -> impl Future<Output = ()> + use<> {
        let until = *INTERACTIVE_UNTIL.lock().unwrap();
        let delay = self.reserve(Instant::now(), until);
        async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
        }
    }

    pub(super) fn interval(&mut self, now: Instant, until: Instant, bytes: usize) -> Duration {
        if now >= until + SMOOTH_FOR {
            self.next_send = None;
            return Duration::ZERO;
        }
        let priority = self.reserve(now, until);
        let due = self.next_send.unwrap_or(now).max(now + priority);
        // Never bank unused bandwidth or send catch-up bursts after a pause.
        self.next_send = Some(due + Duration::from_secs(bytes as u64) / BYTES_PER_SECOND);
        due.duration_since(now)
    }

    pub(super) fn pace(mut self, body: Body) -> Body {
        let chunks = Chunks {
            body: body.into_data_stream(),
            pending: Bytes::new(),
        };
        Body::from_stream(chunks.then(move |chunk| {
            let delay = match &chunk {
                Ok((bytes, until)) => self.interval(Instant::now(), *until, bytes.len()),
                Err(_) => Duration::ZERO,
            };
            async move {
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                chunk.map(|(bytes, _)| bytes)
            }
        }))
    }
}

const MAX_BYTES: u64 = 8 * 1024 * 1024;

// Resolve sibling files on the server. Clients only receive session-local indices.
pub(crate) async fn discover(video: &str, file_id: &str) -> Vec<PathBuf> {
    available(video, file_id, false).await
}

fn is_index(path: &Path) -> bool {
    path.extension()
        .is_some_and(|v| v.eq_ignore_ascii_case("idx"))
}

async fn pair(path: &Path) -> Option<PathBuf> {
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

pub(super) async fn available(video: &str, file_id: &str, bitmap: bool) -> Vec<PathBuf> {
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
            let pgs = bitmap
                && file.extension().is_some_and(|v| {
                    v.eq_ignore_ascii_case("sup") || v.eq_ignore_ascii_case("mks")
                });
            if !(captions::supported(&file) || pgs || (bitmap && pair(&file).await.is_some())) {
                continue;
            }
            if entry.metadata().await.is_ok_and(|m| {
                (1..=if pgs { 128 * 1024 * 1024 } else { MAX_BYTES }).contains(&m.len())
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

pub(super) async fn deliver(session: &Session, key: &str, head: bool) -> Http {
    let data = key.ends_with(".sub");
    let path = key
        .trim_end_matches(".sub")
        .parse::<usize>()
        .ok()
        .and_then(|i| session.sidecars.get(i))
        .ok_or(StatusCode::NOT_FOUND)?;
    let companion;
    let path = if data {
        companion = pair(path).await.ok_or(StatusCode::NOT_FOUND)?;
        &companion
    } else {
        path
    };
    if !fs::canonicalize(path).await.is_ok_and(|v| v == *path) {
        return Err(StatusCode::GONE);
    }
    let meta = fs::symlink_metadata(path)
        .await
        .map_err(|_| StatusCode::GONE)?;
    if data
        || path
            .extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("sup") || v.eq_ignore_ascii_case("mks"))
    {
        if !meta.is_file() || meta.len() > 128 * 1024 * 1024 {
            return Err(StatusCode::GONE);
        }
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = options.open(path).await.map_err(|_| StatusCode::GONE)?;
        if !file
            .metadata()
            .await
            .is_ok_and(|m| m.is_file() && m.len() == meta.len())
        {
            return Err(StatusCode::GONE);
        }
        let body = if head {
            Body::empty()
        } else {
            Body::from_stream(ReaderStream::new(file.take(meta.len())))
        };
        return Ok(([(header::CONTENT_LENGTH, meta.len().to_string())], body).into_response());
    }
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
