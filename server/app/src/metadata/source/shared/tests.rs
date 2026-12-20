use super::{Cache, MAX_AGE, MAX_ENTRIES, Source, slot, trim};
use axum::{Router, routing::get};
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
    for n in 0..=MAX_ENTRIES {
        slot(&mut cache, blake3::hash(&n.to_le_bytes()), due);
    }
    assert_eq!(cache.len(), MAX_ENTRIES);
}

#[tokio::test]
async fn shares_only_successful_requests_in_the_same_batch() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut src = Source {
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
