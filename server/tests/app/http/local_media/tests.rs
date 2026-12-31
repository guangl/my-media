use super::{Indexed, book, capabilities, progress::Update, stream_audio};
use crate::{infrastructure::db::Database, library, media};
use axum::{
    body::{Body, to_bytes},
    extract::{Path, State},
    http::{Request, StatusCode, header},
    response::IntoResponse,
};
use serde_json::{Value, json};
use std::{fs, os::unix::fs::symlink, path::Path as FilePath, sync::Arc};

fn indexed(path: &FilePath) -> Indexed {
    let meta = path.metadata().unwrap();
    Indexed {
        root: path.parent().unwrap().to_str().unwrap().into(),
        path: path.to_str().unwrap().into(),
        fingerprint: format!("{}:0", media::version(&meta)),
        title: "第一章".into(),
        line: Some(1),
        next_line: None,
    }
}

#[test]
fn verifies_the_open_descriptor_and_refuses_links_or_replacements() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Book.txt");
    let moved = dir.path().join("Original.txt");
    fs::write(&path, "第一章").unwrap();
    let item = indexed(&path);
    assert!(item.open_book().is_ok());
    fs::rename(&path, &moved).unwrap();
    fs::write(&path, "第二章").unwrap();
    assert_eq!(item.open_book().unwrap_err(), StatusCode::GONE);
    fs::remove_file(&path).unwrap();
    symlink(&moved, &path).unwrap();
    // Even a fingerprint for the link's destination cannot authorize a symlink.
    assert_eq!(indexed(&path).open_book().unwrap_err(), StatusCode::GONE);
}

#[tokio::test]
async fn audio_supports_head_ranges_and_retry_after_file_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Disc.flac");
    fs::write(&path, b"fLaC01234567").unwrap();
    let track = indexed(&path);
    let request = |method, range| {
        Request::builder()
            .method(method)
            .header(header::RANGE, range)
            .body(Body::empty())
            .unwrap()
    };
    let mime = "audio/flac";
    let part = stream_audio(&track, mime, request("GET", "bytes=4-6"))
        .await
        .unwrap();
    assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(part.headers()[header::CONTENT_TYPE], mime);
    assert_eq!(part.headers()[header::CONTENT_RANGE], "bytes 4-6/12");
    assert_eq!(&to_bytes(part.into_body(), 3).await.unwrap()[..], b"012");
    let head = stream_audio(&track, mime, request("HEAD", "bytes=-5"))
        .await
        .unwrap();
    assert_eq!(head.headers()[header::CONTENT_LENGTH], "5");
    assert!(to_bytes(head.into_body(), 0).await.unwrap().is_empty());
    let beyond = stream_audio(&track, mime, request("GET", "bytes=12-"))
        .await
        .unwrap();
    assert_eq!(beyond.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(beyond.headers()[header::CONTENT_RANGE], "bytes */12");
    fs::write(path, "changed").unwrap();
    assert_eq!(
        stream_audio(&track, mime, request("GET", "bytes=0-"))
            .await
            .unwrap_err(),
        StatusCode::GONE
    );
}

#[tokio::test]
async fn reports_the_creation_gate_and_rejects_invalid_requests_before_database_access() {
    let response = capabilities().await.into_response();
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let body = to_bytes(response.into_body(), 128).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"enabled": library::non_video_enabled()})
    );
    let db = Arc::new(Database::default());
    assert!(matches!(
        Indexed::load(&db, "/tmp/book.txt", 1, Some("novel"), 0).await,
        Err(StatusCode::BAD_REQUEST)
    ));
    assert_eq!(
        book(State(db), Path(("id".into(), 1, "files".into(), 0)))
            .await
            .unwrap_err(),
        StatusCode::NOT_FOUND
    );
}

#[test]
fn accepts_named_progress_fields_only_once() {
    for invalid in [
        r#"[0,0,0,0]"#,
        r#"{"index":1,"version":1,"positionMs":0,"fraction":0,"extra":0}"#,
        r#"{"index":1,"version":1,"positionMs":0,"fraction":0,"index":2}"#,
    ] {
        assert!(serde_json::from_str::<Update>(invalid).is_err());
    }
    assert!(
        serde_json::from_str::<Update>(r#"{"index":1,"version":1,"positionMs":0,"fraction":0.5}"#)
            .is_ok()
    );
}
