use super::{allowed, relay};
use axum::{
    Json, Router,
    body::to_bytes,
    http::{HeaderMap, StatusCode},
    response::Redirect,
    routing::post,
};
use serde_json::{Value, json};
use tokio::net::TcpListener;

#[test]
fn limits_subscriptions_requests_to_client_actions() {
    assert!(allowed("preview"));
    assert!(allowed("anibt"));
    assert!(allowed("people"));
    assert!(!allowed("people/search"));
    assert!(allowed("torrent"));
    assert!(!allowed("cutover"));
    assert!(!allowed("../state"));
}

#[tokio::test]
async fn relays_json_without_caching_credentials_redirecting_or_reencoding() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let app = Router::new()
        .route(
            "/api/discover",
            post(
                |headers: HeaderMap, Json(payload): Json<Value>| async move {
                    assert_eq!(headers["authorization"], "Bearer test-only");
                    assert_eq!(payload, json!({"kind":"series","q":"海岸","season":2}));
                    (StatusCode::OK, "[ { \"season\": 2 } ]")
                },
            ),
        )
        .route(
            "/api/save",
            post(|| async { (StatusCode::BAD_REQUEST, r#"{"detail":"重复"}"#) }),
        )
        .route(
            "/api/state",
            post(|| async { Redirect::temporary("/api/discover") }),
        )
        .route("/api/preview", post(|| async { r#"{"bad":"\uD800"}"# }))
        .route("/api/interval", post(|| async { r#"{"n":1e400}"# }))
        .route("/api/refresh", post(|| async { "{} invalid" }));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let query = json!({"kind":"series","q":"海岸","season":2});
    let reply = relay(&base, "test-only", "discover", &query).await;
    assert_eq!(reply.status(), StatusCode::OK);
    assert_eq!(reply.headers()["cache-control"], "no-store");
    assert_eq!(reply.headers()["content-type"], "application/json");
    assert_eq!(
        to_bytes(reply.into_body(), 100).await.unwrap(),
        "[ { \"season\": 2 } ]"
    );
    let error = relay(&base, "test-only", "save", &query).await;
    assert_eq!(error.status(), StatusCode::BAD_REQUEST);
    for action in ["state", "refresh", "preview", "interval"] {
        let reply = relay(&base, "test-only", action, &query).await;
        assert_eq!(reply.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(reply.headers()["cache-control"], "no-store");
    }
    server.abort();
}
