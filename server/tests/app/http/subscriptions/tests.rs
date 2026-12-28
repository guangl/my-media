use super::{allowed, relay, respond};
use crate::infrastructure::{
    accepts_gzip,
    db::Database,
    rpc::mymedia::subscriptions::v1::{ExecuteRequest, ExecuteResponse},
};
use axum::{
    Json, Router,
    body::{Bytes, to_bytes},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::post,
};
use buffa::Message;
use flate2::read::GzDecoder;
use serde_json::{Value, json};
use std::io::Read;
use tokio::net::TcpListener;

const EXECUTE: &str = "/mymedia.subscriptions.v1.SubscriptionsService/Execute";

fn decode(headers: &HeaderMap, body: &Bytes) -> (String, Value) {
    assert_eq!(headers["content-type"], "application/proto");
    assert_eq!(headers["connect-protocol-version"], "1");
    let request = ExecuteRequest::decode_from_slice(body).unwrap();
    (
        request.action,
        serde_json::from_str(&request.parameters_json).unwrap(),
    )
}

fn reply(raw: &str) -> Response {
    let response = ExecuteResponse {
        result_json: raw.to_owned(),
        ..Default::default()
    };
    (
        [("content-type", "application/proto")],
        response.encode_to_vec(),
    )
        .into_response()
}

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
async fn relays_json_without_caching_credentials_redirecting_or_reencoding() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let app = Router::new().route(
        EXECUTE,
        post(|headers: HeaderMap, body: Bytes| async move {
            assert_eq!(headers["authorization"], "Bearer test-only");
            let (action, payload) = decode(&headers, &body);
            assert_eq!(payload, json!({"kind":"series","q":"海岸","season":2}));
            match action.as_str() {
                "discover" => reply("[ { \"season\": 2 } ]"),
                "save" => (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"code":"invalid_argument","message":"重复"})),
                )
                    .into_response(),
                "state" => Redirect::temporary(EXECUTE).into_response(),
                "preview" => reply(r#"{"bad":"\uD800"}"#),
                "interval" => reply(r#"{"n":1e400}"#),
                "refresh" => reply("{} invalid"),
                _ => panic!("unexpected {action}"),
            }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let query = json!({"kind":"series","q":"海岸","season":2});
    let database = Database::default();
    let reply = relay(
        &base,
        "test-only",
        "discover",
        query.clone(),
        &database,
        false,
    )
    .await;
    assert_eq!(reply.status(), StatusCode::OK);
    assert_eq!(reply.headers()["cache-control"], "no-store");
    assert_eq!(reply.headers()["content-type"], "application/json");
    assert_eq!(
        to_bytes(reply.into_body(), 100).await.unwrap(),
        "[ { \"season\": 2 } ]"
    );
    let error = relay(&base, "test-only", "save", query.clone(), &database, false).await;
    assert_eq!(error.status(), StatusCode::BAD_REQUEST);
    let bytes = to_bytes(error.into_body(), 100).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap(),
        json!({"detail":"重复"})
    );
    for action in ["state", "refresh", "preview", "interval"] {
        let reply = relay(&base, "test-only", action, query.clone(), &database, false).await;
        assert_eq!(reply.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(reply.headers()["cache-control"], "no-store");
    }
    server.abort();
}

#[tokio::test]
async fn reserves_the_receipt_handshake_and_never_exposes_upstream_proofs() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let app= Router::new().route(EXECUTE,post(|headers:HeaderMap, body:Bytes| async move{
            let (action,payload)=decode(&headers,&body);
            if action == "save" {
                assert_eq!(payload, json!({"show":{}}));
                return reply(r#"{"detail":[{"_deliveries":[1234],"_readiness":true}],"meta":{"_deliveries":1234},"meta":{}}"#);
            }
            if action == "import" {
                return reply(r#"{"detail":{"\u005fdeliveries":[1234]},"detail":"invalid"}"#);
            }
            assert_eq!(action,"state");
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
            if payload["error"] == true {
                return (StatusCode::BAD_REQUEST, Json(json!({"code":"invalid_argument","message":"请求无效","details":[snapshot]}))).into_response();
            }
            reply(&snapshot.to_string())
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
        let reply = relay(&base, "test", "state", payload, database, false).await;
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
        if error {
            assert_eq!(output, json!({"detail":"请求无效"}));
            continue;
        }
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
        let reply = relay(&base, "test", action, payload, &offline, false).await;
        let bytes = to_bytes(reply.into_body(), 1024).await.unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("1234"));
        assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
    }
    server.abort();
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
