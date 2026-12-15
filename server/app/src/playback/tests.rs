use super::{boundaries, inspect, range};
use axum::http::{StatusCode, header};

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
