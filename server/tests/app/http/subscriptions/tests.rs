use super::{allowed, relay, respond, scrub};
use crate::infrastructure::{accepts_gzip, db::Database};
use axum::{
    body::to_bytes,
    http::{HeaderMap, StatusCode},
};
use flate2::read::GzDecoder;
use mymedia_acquisition::Acquisition;
use serde_json::{Value, json};
use std::io::Read;

#[test]
fn limits_subscriptions_requests_to_client_actions() {
    assert!(allowed("preview"));
    assert!(allowed("backfill"));
    assert!(allowed("anibt"));
    assert!(allowed("people"));
    assert!(!allowed("people/search"));
    assert!(!allowed("credit"));
    assert!(!allowed("collection"));
    assert!(!allowed("deleteConfirmed"));
    assert!(!allowed("previewDelete"));
    assert!(allowed("torrent"));
    assert!(!allowed("cutover"));
    assert!(!allowed("../state"));
}

#[tokio::test]
async fn writes_and_reads_only_the_host_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("subscriptions.json");
    let (owner, _) = Acquisition::hosted(path.clone(), |_| Ok(false)).unwrap();
    let database = Database::default();
    for (action, payload, status) in [
        ("interval", json!({"minutes":27}), StatusCode::OK),
        ("interval", json!([]), StatusCode::BAD_REQUEST),
        (
            "state",
            json!({"_credits":true,"_readiness":true}),
            StatusCode::OK,
        ),
    ] {
        let response = relay(&owner, action, payload, &database, false).await;
        assert_eq!(response.status(), status);
        assert_eq!(response.headers()["cache-control"], "no-store");
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 100_000).await.unwrap())
                .unwrap();
        if action == "state" {
            assert_eq!(body["interval"], 27);
            assert!(body.get("_deliveries").is_none());
            assert!(body.get("_credits").is_none());
        }
    }
    let state: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(state["interval"], 27);
}

#[test]
fn reserves_the_receipt_handshake_and_never_exposes_internal_proofs() {
    let mut value = json!({"_credits":true,"nested":[{"_deliveries":[123],"child":{"_readiness":true,"_movie":123,"visible":true}}]});
    scrub(&mut value);
    assert_eq!(value, json!({"nested":[{"child":{"visible":true}}]}));
}

#[tokio::test]
async fn only_compress_large_state_responses_for_accepting_clients() {
    let body = json!({"jobs": "订阅".repeat(1600)})
        .to_string()
        .into_bytes();
    for (state, accept, compressed) in [
        (true, "br, gzip", true),
        (true, "gzip;q=0", false),
        (true, "identity", false),
        (false, "gzip", false),
    ] {
        let mut headers = HeaderMap::new();
        headers.insert("accept-encoding", accept.parse().unwrap());
        let response = respond(body.clone(), state, accepts_gzip(&headers));
        assert_eq!(response.headers()["cache-control"], "no-store");
        assert_eq!(response.headers().contains_key("vary"), state);
        assert_eq!(
            response.headers().contains_key("content-encoding"),
            compressed
        );
        let bytes = to_bytes(response.into_body(), body.len()).await.unwrap();
        if compressed {
            assert!(bytes.len() < body.len());
            let mut decoded = Vec::new();
            GzDecoder::new(bytes.as_ref())
                .read_to_end(&mut decoded)
                .unwrap();
            assert_eq!(decoded, body);
        } else {
            assert_eq!(bytes.as_ref(), body.as_slice());
        }
    }
    assert!(
        !respond(vec![1; 50], true, true)
            .headers()
            .contains_key("content-encoding")
    );
}
