use super::{COOLDOWN, Cache, MAX_AGE, MAX_ENTRIES, Source, slot, trim};
use axum::{Router, http::StatusCode, routing::get};
use connectrpc::ConnectError;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;
use tokio::net::TcpListener;

#[test]
fn respects_expiry_and_capacity() {
    let mut cache = Cache::new();
    let key = blake3::hash(b"first");
    let due = Instant::now() - MAX_AGE;
    let first = slot(&mut cache, key, due);
    assert!(Arc::ptr_eq(&first, &slot(&mut cache, key, due)));
    cache.get_mut(&key).unwrap().started = due;
    trim(&mut cache);
    assert!(cache.is_empty());
    let failed = slot(&mut cache, key, due);
    failed
        .set(Err((
            Instant::now() - COOLDOWN,
            ConnectError::unavailable("offline"),
        )))
        .unwrap();
    assert!(!Arc::ptr_eq(&failed, &slot(&mut cache, key, due)));
    for n in 0..=MAX_ENTRIES {
        slot(&mut cache, blake3::hash(&n.to_le_bytes()), due);
    }
    assert_eq!(cache.len(), MAX_ENTRIES);
}

#[tokio::test]
async fn shares_responses_and_cools_down_transient_failures() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut src = Source {
        cache: None,
        name: "bangumi".into(),
        base: format!("http://{}", listener.local_addr().unwrap()),
        key: String::new(),
        lang: "zh-CN".into(),
        kind: "tv".into(),
        batch: Some(("a".into(), Instant::now())),
    };
    let calls = Arc::new(AtomicUsize::new(0));
    let app = Router::new().route(
        "/",
        get(move || {
            let n = calls.fetch_add(1, Ordering::Relaxed);
            async move {
                if n == 0 {
                    "invalid".to_owned()
                } else {
                    n.to_string()
                }
            }
        }),
    );
    let failures = Arc::new(AtomicUsize::new(0));
    let counter = failures.clone();
    let app = app.route(
        "/slow",
        get(move || {
            counter.fetch_add(1, Ordering::Relaxed);
            async { StatusCode::SERVICE_UNAVAILABLE }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let post = |body: &str| {
        super::super::HTTP
            .post("http://localhost/search")
            .body(body.to_owned())
    };
    assert_ne!(
        src.request_key("a", &post("one")),
        src.request_key("a", &post("two"))
    );
    let (left, right) = tokio::join!(src.shared(src.get("/slow")), src.shared(src.get("/slow")));
    assert!(left.is_err() && right.is_err());
    assert!(src.shared(src.get("/slow")).await.is_err());
    assert_eq!(failures.load(Ordering::Relaxed), 1);
    assert!(src.shared(src.get("/")).await.is_err());
    let (a, b) = tokio::join!(src.shared(src.get("/")), src.shared(src.get("/")));
    assert!(Arc::ptr_eq(&a.unwrap(), &b.unwrap()));
    assert_eq!(*src.shared(src.get("/")).await.unwrap(), 1);
    src.batch = Some(("a".into(), Instant::now()));
    assert_eq!(*src.shared(src.get("/")).await.unwrap(), 2);
    src.lang = "ja".into();
    assert_eq!(*src.shared(src.get("/")).await.unwrap(), 3);
    src.key = "new".into();
    assert_eq!(*src.shared(src.get("/")).await.unwrap(), 4);
    src.batch = Some(("b".into(), Instant::now() - MAX_AGE));
    assert_eq!(*src.shared(src.get("/")).await.unwrap(), 5);
    src.batch = None;
    assert_eq!(*src.shared(src.get("/")).await.unwrap(), 6);
    server.abort();
}
