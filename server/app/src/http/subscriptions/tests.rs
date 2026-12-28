use super::{allowed, relay};
use crate::db::Database;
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
    assert!(allowed("backfill"));
    assert!(allowed("anibt"));
    assert!(allowed("people"));
    assert!(!allowed("people/search"));
    assert!(!allowed("credit"));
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
    let database = Database::default();
    let reply = relay(&base, "test-only", "discover", query.clone(), &database).await;
    assert_eq!(reply.status(), StatusCode::OK);
    assert_eq!(reply.headers()["cache-control"], "no-store");
    assert_eq!(reply.headers()["content-type"], "application/json");
    assert_eq!(
        to_bytes(reply.into_body(), 100).await.unwrap(),
        "[ { \"season\": 2 } ]"
    );
    let error = relay(&base, "test-only", "save", query.clone(), &database).await;
    assert_eq!(error.status(), StatusCode::BAD_REQUEST);
    for action in ["state", "refresh", "preview", "interval"] {
        let reply = relay(&base, "test-only", action, query.clone(), &database).await;
        assert_eq!(reply.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(reply.headers()["cache-control"], "no-store");
    }
    server.abort();
}

#[tokio::test]
async fn reserves_the_receipt_handshake_and_never_exposes_upstream_proofs() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let app = Router::new()
        .route("/api/state", post(|Json(payload): Json<Value>| async move {
            assert!(payload.get("_deliveries").is_none());
            assert!(payload.get("_credits").is_none());
            assert_eq!(payload["nested"], json!([{}]));
            assert_eq!(payload.get("_readiness"), payload["configured"].as_bool().unwrap().then_some(&Value::Bool(true)));
            let mut snapshot = json!({
                "jobs":{"job":{"tag":"job","key":"work","state":"完成","readiness":{"ready":true}}},
                "shows":{"work":{"kind":"av"}},
                "_credits":[{"ref":"private"}],
                "compact":payload["compact"]
            });
            if payload["legacy"] != true {
                snapshot["_deliveries"] = json!({"job":[9,4321,2048,1_770_000_000_000_000_001_i64]});
            }
            let status = if payload["error"] == true { StatusCode::BAD_REQUEST } else { StatusCode::OK };
            (status, Json(snapshot))
        }))
        .route("/api/save", post(|Json(payload): Json<Value>| async move {
            assert_eq!(payload, json!({"show":{}}));
            (StatusCode::BAD_REQUEST, r#"{"detail":[{"_deliveries":[1234],"_readiness":true}],"meta":{"_deliveries":1234},"meta":{}}"#)
        }))
        .route("/api/import", post(|| async {
            r#"{"detail":{"\u005fdeliveries":[1234]},"detail":"invalid"}"#
        }));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let empty = Database::default();
    // An unconfigured database must not ask for receipts. A configured but
    // unreachable database must not make a working transfer dashboard fail.
    let offline = Database::new(Some(
        "postgresql://127.0.0.1:0/mymedia_test_subscription".into(),
    ));
    for (configured, compact, error, legacy) in [
        (false, false, false, false),
        (true, true, false, true),
        (true, false, true, false),
        (true, true, false, false),
        (true, false, false, false),
    ] {
        let database = if configured { &offline } else { &empty };
        let payload = json!({"compact":compact,"error":error,"legacy":legacy,"configured":configured,
                             "_credits":true, "_readiness":!configured, "_deliveries":{"fake":1},"nested":[{"_readiness":true}]});
        let reply = relay(&base, "test", "state", payload, database).await;
        assert_eq!(
            reply.status(),
            if error {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::OK
            }
        );
        let bytes = to_bytes(reply.into_body(), 2048).await.unwrap();
        let output: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(output["compact"], compact);
        assert!(!String::from_utf8_lossy(&bytes).contains("4321"));
        assert!(output.get("_deliveries").is_none());
        assert!(output.get("_credits").is_none());
        let job = &output["jobs"]["job"];
        assert_eq!(job["state"], "完成");
        if configured && !legacy && !error {
            assert_eq!(job["readiness"]["stage"], "unavailable");
            assert_eq!(job["readiness"]["ready"], false);
        } else {
            assert!(job.get("readiness").is_none());
        }
    }
    for (action, expected) in [
        ("save", json!({"detail":[{}],"meta":{}})),
        ("import", json!({"detail":"invalid"})),
    ] {
        let payload = json!({"show":{"_deliveries":[1234]},"_readiness":true});
        let reply = relay(&base, "test", action, payload, &offline).await;
        let bytes = to_bytes(reply.into_body(), 1024).await.unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("1234"));
        assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
    }
    server.abort();
}
