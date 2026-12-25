use super::discs;
use axum::{
    body::{Body, Bytes},
    extract::Request,
    http::{Method, StatusCode, header},
    response::IntoResponse,
};
use std::{
    fs::OpenOptions,
    io::{Read, Seek, SeekFrom},
    os::unix::fs::OpenOptionsExt,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt, BufReader};
use tokio_stream::StreamExt;
use tokio_util::io::ReaderStream;

pub(crate) fn range(s: &str, len: u64) -> Option<(u64, u64)> {
    let (a, b) = s.strip_prefix("bytes=")?.split_once('-')?;
    let last = len.checked_sub(1)?;
    if a.is_empty() {
        let suffix = b.parse::<u64>().ok()?;
        return (suffix > 0).then(|| (len.saturating_sub(suffix), last));
    }
    let start = a.parse::<u64>().ok()?;
    let end = if b.is_empty() {
        last
    } else {
        last.min(b.parse().ok()?)
    };
    (start <= end).then_some((start, end))
}

pub(crate) async fn original(
    path: &str,
    fp: &str,
    disc: Option<&discs::Layout>,
    req: Request,
) -> Result<axum::response::Response, StatusCode> {
    let file = path.to_owned();
    let fp = fp.to_owned();
    let layout = disc.cloned();
    // Keep open, stat, seek and first read on a single worker. Native disc
    // readers must await their permit and first bytes on the async runtime.
    let prepared =
        tokio::task::spawn_blocking(move || open_range(&file, &fp, layout.as_ref(), req))
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)??;
    match prepared {
        PreparedRange::Ready(response) => Ok(response),
        PreparedRange::Native(builder, start, len) => {
            let reader = disc
                .and_then(|layout| layout.native.as_ref())
                .ok_or(StatusCode::GONE)?;
            let body = reader
                .stream(path, start, len)
                .await
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
            Ok(builder
                .header(header::CONTENT_LENGTH, len)
                .body(body)
                .unwrap())
        }
    }
}

enum PreparedRange {
    Ready(axum::response::Response),
    Native(axum::http::response::Builder, u64, u64),
}

pub(crate) const READ_BLOCK: usize = 128 * 1024;

fn open_range(
    path: &str,
    fp: &str,
    disc: Option<&discs::Layout>,
    req: Request,
) -> std::result::Result<PreparedRange, StatusCode> {
    let mut f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| StatusCode::GONE)?;
    let m = f.metadata().map_err(|_| StatusCode::GONE)?;
    if !m.is_file() || !fp.starts_with(&format!("{}:", super::version(&m))) {
        return Err(StatusCode::GONE);
    }
    let size = disc.map_or(m.len(), |layout| layout.length);
    // Different angles share an image fingerprint but not the response bytes.
    let mut digest = blake3::Hasher::new();
    digest.update(
        fp.split_once(":prepared:")
            .map_or(fp, |(_, hash)| hash)
            .as_bytes(),
    );
    if let Some(layout) = disc {
        for part in &layout.parts {
            if part
                .start
                .checked_add(part.length)
                .is_none_or(|end| end > m.len())
            {
                return Err(StatusCode::GONE);
            }
            digest.update(&part.start.to_le_bytes());
            digest.update(&part.length.to_le_bytes());
        }
    }
    let etag = format!("\"{}\"", digest.finalize().to_hex());
    if let Some(expected) = req.headers().get(header::IF_MATCH)
        && expected != "*"
        && expected != etag.as_str()
    {
        return Err(StatusCode::PRECONDITION_FAILED);
    }
    let mime = match std::path::Path::new(path)
        .extension()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .to_str()
    {
        Some("mp4" | "m4v") => "video/mp4",
        Some("mov") => "video/quicktime",
        Some("mkv") => "video/x-matroska",
        Some("webm") => "video/webm",
        _ => "application/octet-stream",
    };
    // Only a strong ETag can validate a resume. We do not emit Last-Modified.
    // An obsolete offset may exceed the new size, so check before parsing Range.
    let requested = req.headers().get(header::RANGE).filter(|_| {
        req.headers()
            .get(header::IF_RANGE)
            .is_none_or(|expected| expected == etag.as_str())
    });
    let mut builder = axum::http::Response::builder()
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::ETAG, etag)
        .header(header::CONTENT_TYPE, mime);
    let (start, len) = if let Some(bytes) = requested {
        let Some((start, end)) = bytes.to_str().ok().and_then(|v| range(v, size)) else {
            return Ok(PreparedRange::Ready(
                (
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    [(header::CONTENT_RANGE, format!("bytes */{size}"))],
                )
                    .into_response(),
            ));
        };
        builder = builder
            .status(206)
            .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
        (start, end - start + 1)
    } else {
        (0, size)
    };
    let body = if req.method() == Method::HEAD || len == 0 {
        Body::empty()
    } else if disc.is_some_and(|layout| layout.native.is_some()) {
        return Ok(PreparedRange::Native(builder, start, len));
    } else {
        let parts = if let Some(layout) = disc {
            layout.range(start, len).ok_or(StatusCode::GONE)?.parts
        } else {
            vec![discs::Extent { start, length: len }]
        };
        f.seek(SeekFrom::Start(parts[0].start))
            .map_err(|_| StatusCode::GONE)?;
        if parts.len() == 1 {
            // Bound the initial read even for open-ended ranges. The rest
            // stays demand-driven: dropping the body cancels further reads.
            let n = len.min(READ_BLOCK as u64);
            let mut first = vec![0; n as usize];
            f.read_exact(&mut first).map_err(|_| StatusCode::GONE)?;
            if n == len {
                Body::from(first)
            } else {
                let rest = tokio::fs::File::from_std(f).take(len - n);
                Body::from_stream(
                    tokio_stream::once(Ok(Bytes::from(first)))
                        .chain(ReaderStream::with_capacity(rest, READ_BLOCK)),
                )
            }
        } else {
            let mut f = tokio::fs::File::from_std(f);
            // Keep one descriptor open for the entire range. Backpressure and
            // cancellation propagate through the bounded pipe on a client seek.
            let (reader, mut writer) = tokio::io::duplex(256 * 1024);
            tokio::spawn(async move {
                for (i, part) in parts.into_iter().enumerate() {
                    if i != 0 {
                        f.seek(std::io::SeekFrom::Start(part.start)).await?;
                    }
                    let mut chunk =
                        BufReader::with_capacity(128 * 1024, (&mut f).take(part.length));
                    if tokio::io::copy_buf(&mut chunk, &mut writer).await? != part.length {
                        break;
                    }
                }
                Ok::<_, std::io::Error>(())
            });
            Body::from_stream(ReaderStream::with_capacity(reader, 128 * 1024))
        }
    };
    Ok(PreparedRange::Ready(
        builder
            .header(header::CONTENT_LENGTH, len)
            .body(body)
            .unwrap(),
    ))
}
