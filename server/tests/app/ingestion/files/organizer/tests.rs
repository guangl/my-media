use super::{COMPARE, DESTINATIONS, checked_path, remote_compare, remote_names};
use crate::infrastructure::rpc::mymedia::organizer::v1::{
    Advice, CompareRequest, CompareResponse, Comparison, DestinationsRequest, DestinationsResponse,
};
use crate::ingestion::files::Item;
use axum::{
    Router,
    body::Bytes,
    http::{HeaderMap, StatusCode, header::CONTENT_TYPE},
    routing::post,
};
use buffa::Message;
use serde_json::json;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::net::TcpListener;

fn sample(id: &str) -> Item {
    Item {
        subscription: Default::default(),
        preserve_stem: false,
        metadata_title: false,
        scope_conflict: false,
        tracks: Default::default(),
        id: id.into(),
        root: "/media".into(),
        roots: vec![],
        path: format!("/media/Lake/Season 1/{id}.mkv").into(),
        fingerprint: String::new(),
        title: "Lake".into(),
        year: "2024".into(),
        season: "01".into(),
        episode: id.into(),
        naming: "{title}/{season}/{title} E{episode}".into(),
        quality: "1080p".into(),
        valid: true,
    }
}

#[test]
fn rejects_untrusted_relative_paths_before_joining_a_root() {
    for unsafe_name in [
        "",
        "/root/file",
        "../file",
        "dir/../file",
        "a//b",
        "a/./b",
        "a/",
        "x\\y",
        "a/ b",
        "a/.file",
        "a/b/c/d/e/f/g",
        "a\n",
    ] {
        assert!(
            checked_path(unsafe_name, "{title}").is_err(),
            "{unsafe_name:?}"
        );
    }
    assert!(checked_path("dir/file", "{flat}{title}").is_err());
    assert_eq!(checked_path("a/b", "{title}").unwrap(), Path::new("a/b"));
}

#[tokio::test]
async fn one_binary_call_per_batch_protects_paths_and_revisions() {
    let calls = Arc::new(AtomicUsize::new(0));
    let names = calls.clone();
    let compare = calls.clone();
    let app = Router::new()
        .route(
            DESTINATIONS,
            post(move |headers: HeaderMap, body: Bytes| async move {
                assert_eq!(headers[CONTENT_TYPE], "application/proto");
                assert_eq!(headers["connect-protocol-version"], "1");
                let request = DestinationsRequest::decode_from_slice(&body).unwrap();
                assert_eq!(request.releases.len(), 2);
                assert_eq!(request.releases[0].parent, "Lake/Season 1");
                assert_eq!(request.releases[1].original, "02");
                let paths = match names.fetch_add(1, Ordering::SeqCst) {
                    0 => vec!["Lake/01/Lake E01".into(), "Lake/01/Lake E02".into()],
                    1 => vec!["Lake".into()],
                    _ => vec!["ok".into(), "../unsafe".into()],
                };
                (
                    [(CONTENT_TYPE, "application/proto")],
                    DestinationsResponse {
                        paths,
                        ..Default::default()
                    }
                    .encode_to_vec(),
                )
            }),
        )
        .route(
            COMPARE,
            post(move |body: Bytes| async move {
                let request = CompareRequest::decode_from_slice(&body).unwrap();
                assert_eq!(request.groups.len(), 2);
                assert_eq!(request.groups[0].files[0].name, "extended");
                assert!(!String::from_utf8_lossy(&body).contains("private"));
                assert!(request.groups[0].files[0].info_json.contains("channels"));
                let valid = compare.fetch_add(1, Ordering::SeqCst) == 3;
                let mut groups = vec![Comparison::default(); 2];
                for g in &mut groups {
                    g.files = vec![
                        Advice {
                            warnings: vec!["unique".into()],
                            edition: "extended".into(),
                            ..Default::default()
                        };
                        2
                    ];
                    g.keep = Some(if valid { 1 } else { 5 });
                    g.reason = "resolution".into();
                }
                (
                    [(CONTENT_TYPE, "application/proto")],
                    CompareResponse {
                        groups,
                        ..Default::default()
                    }
                    .encode_to_vec(),
                )
            }),
        );
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", socket.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
    let pair = [&sample("01"), &sample("02")];
    let paths = remote_names(&base, &pair).await.unwrap();
    assert_eq!(paths["02"], Path::new("Lake/01/Lake E02"));
    for _ in 0..2 {
        assert!(remote_names(&base, &pair).await.is_err());
    }
    let a = json!({"id":"private-a","path":"/private/extended/movie.mp4","revision":"private-r","info":{"private":"note","tracks":[{"kind":"audio","title":"private","path":"private","channels":"6"}]}});
    let b = json!({"id":"private-b","path":"/private/movie.mp4","revision":"private-s"});
    let mut groups = vec![json!({"kind":"related","files":[a,b]}); 2];
    remote_compare(&base, &mut groups).await.unwrap();
    assert_eq!(
        groups[0]["recommendation"],
        json!({"id":"private-b","reason":"resolution"})
    );
    assert_eq!(groups[1]["files"][0]["warnings"], json!(["unique"]));
    assert_eq!(groups[0]["files"][0]["path"], a["path"]);
    assert_eq!(groups[1]["files"][1]["revision"], b["revision"]);
    assert!(remote_compare(&base, &mut groups).await.is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 5);
    server.abort();
}

#[tokio::test]
async fn unavailable_organizer_uses_local_names_and_comparison_but_denials_are_final() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new()
        .route(
            &format!("/deny{DESTINATIONS}"),
            post(|| async {
                (
                    StatusCode::FORBIDDEN,
                    [(CONTENT_TYPE, "application/json")],
                    "{}",
                )
            }),
        )
        .fallback(|| async { StatusCode::SERVICE_UNAVAILABLE });
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let item = sample("01");
    assert!(remote_names(&base, &[&item]).await.unwrap().is_empty());
    assert!(
        remote_names(&format!("{base}/deny"), &[&item])
            .await
            .is_err()
    );
    let mut groups = vec![json!({"kind":"related","files":[
        {"id":"a","path":"Lake.mkv","bytes":10,"problem":""},
        {"id":"b","path":"Lake.mp4","bytes":20,"problem":""}
    ]})];
    let mut expected = groups.clone();
    media_organizer_core::compare(&mut expected);
    assert_ne!(groups, expected);
    remote_compare(&base, &mut groups).await.unwrap();
    assert_eq!(groups, expected);
    server.abort();
}
