use super::live::Transfer;
use super::{acquire_probe, boundaries, inspect, original, range};
use crate::scanner::version;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use std::io::Write;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::NamedTempFile;
use tokio::sync::Semaphore;

#[tokio::test]
async fn probe_queue_bounds_waiters_and_releases_slots() {
    let probes = Semaphore::new(1);
    let waiting = Semaphore::new(1);
    let hold = probes.acquire().await.unwrap();
    let limit = Duration::from_secs(2);
    {
        let queued = acquire_probe(&probes, &waiting, limit);
        tokio::pin!(queued);
        tokio::select! {
            biased;
            _ = &mut queued => panic!("a busy probe should queue"),
            _ = std::future::ready(()) => {}
        }
        assert_eq!(waiting.available_permits(), 0);
        assert!(acquire_probe(&probes, &waiting, limit).await.is_err());
    }
    assert_eq!(waiting.available_permits(), 1);
    assert!(
        acquire_probe(&probes, &waiting, Duration::ZERO)
            .await
            .is_err()
    );
    assert_eq!(waiting.available_permits(), 1);
    let (result, ()) =
        tokio::join!(biased; acquire_probe(&probes, &waiting, limit), async {drop(hold)});
    let permit = result.unwrap();
    assert_eq!(waiting.available_permits(), 1);
    assert_eq!(probes.available_permits(), 0);
    drop(permit);
    assert_eq!(probes.available_permits(), 1);
}

#[tokio::test]
async fn missing_video_cannot_produce_a_keyframe_index() {
    let path = "/dev/null/missing.mp4";
    assert!(inspect(path).await.is_err());
    assert!(boundaries("", path, 12., 0.).await.is_err());
}

#[test]
fn handles_single_media_ranges() {
    for (input, expected) in [
        ("bytes=0-0", Some((0, 0))),
        ("bytes=3-99", Some((3, 7))),
        ("bytes=-2", Some((6, 7))),
        ("bytes=7-", Some((7, 7))),
        ("bytes=8-", None),
        ("bytes=1-0", None),
        ("bytes=-0", None),
        ("bytes=0-2,5-7", None),
    ] {
        assert_eq!(range(input, 8), expected);
    }
}

#[tokio::test]
async fn rejects_invalid_and_truncated_mp4_initialization_boxes() {
    for bytes in [
        &b"\0\0\0\x08moov"[..],
        b"\0\0\0\x07ftyp",
        b"\0\x10\0\x01ftyp",
        b"\0\0\0\x08ftyp\0\0\0\x09moov",
        b"\0\0\0\x08ftyp\0\0\0\x08moof",
    ] {
        assert!(super::read_init(&mut &bytes[..]).await.is_err());
    }
}

#[tokio::test]
async fn subtitle_headers_distinguish_bitmap_styled_text_and_unavailable_tracks() {
    let session = super::Session {
        disc: None,
        sidecars: Vec::new(),
        id: String::new(),
        path: String::new(),
        fp: String::new(),
        mode: "direct".into(),
        audio: 0,
        companions: Vec::new(),
        companion: None,
        subtitles: [
            "hdmv_pgs_subtitle",
            "dvd_subtitle",
            "ssa",
            "subrip",
            "unknown",
        ]
        .map(String::from)
        .into(),
        duration: 16.,
        fmp4: false,
        points: vec![],
        clusters: None,
        canvas: (1920, 1080),
        preview: 0.into(),
    };
    for (resource, expected) in [
        ("0-0", "application/octet-stream"),
        ("1-0", "application/octet-stream"),
        ("2-0", "application/x-mymedia-ass-png"),
        ("3-15", "text/vtt; charset=utf-8"),
    ] {
        let response = super::subtitles::deliver(&session, resource, true)
            .await
            .unwrap();
        assert_eq!(response.headers()[header::CONTENT_TYPE], expected);
    }
    for (resource, status) in [
        ("4-0", StatusCode::UNSUPPORTED_MEDIA_TYPE),
        ("3-16", StatusCode::NOT_FOUND),
        ("0", StatusCode::NOT_FOUND),
    ] {
        assert_eq!(
            super::subtitles::deliver(&session, resource, true)
                .await
                .unwrap_err(),
            status
        );
    }
}

#[tokio::test]
async fn resumes_only_when_if_range_matches_the_strong_media_tag() {
    let mut file = NamedTempFile::new().unwrap();
    file.write_all(b"abcdefgh").unwrap();
    let path = file.path().to_str().unwrap();
    let fp = format!("{}:0", version(&file.as_file().metadata().unwrap()));
    let head = Request::head("/").body(Body::empty()).unwrap();
    let response = original(path, &fp, None, head).await.unwrap();
    let tag = response.headers()[header::ETAG].to_str().unwrap();
    let weak = format!("W/{tag}");
    for (validator, range, status, expected) in [
        (tag, "bytes=4-", StatusCode::PARTIAL_CONTENT, "efgh"),
        (&weak, "bytes=4-", StatusCode::OK, "abcdefgh"),
        (r#""old""#, "bytes=4-", StatusCode::OK, "abcdefgh"),
        (r#""old""#, "bytes=20-", StatusCode::OK, "abcdefgh"),
    ] {
        let req = Request::get("/")
            .header(header::IF_RANGE, validator)
            .header(header::RANGE, range)
            .body(Body::empty())
            .unwrap();
        let reply = original(path, &fp, None, req).await.unwrap();
        assert_eq!(reply.status(), status);
        assert_eq!(reply.headers()[header::ETAG], tag);
        assert_eq!(
            reply.headers().contains_key(header::CONTENT_RANGE),
            status == StatusCode::PARTIAL_CONTENT
        );
        assert_eq!(to_bytes(reply.into_body(), 8).await.unwrap(), expected);
    }
}

#[tokio::test]
async fn sustained_download_keeps_source_active_without_progress_reports() {
    let transfer = Arc::<Transfer>::default();
    let previous = Instant::now() - Duration::from_secs(60);
    assert_eq!(transfer.latest(previous), previous);
    let before = Instant::now();
    let body = transfer.clone().track(Body::from("download"));
    assert_eq!(to_bytes(body, 8).await.unwrap(), "download");
    assert!(transfer.latest(previous) >= before);
    let heartbeat = Instant::now();
    assert_eq!(transfer.latest(heartbeat), heartbeat);
}
