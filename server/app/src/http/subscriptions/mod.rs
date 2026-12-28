use crate::{db::Database, prefetch, subscriptions};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use reqwest::{Client, redirect::Policy};
use serde_json::{Value, json};
use std::{
    env,
    sync::{Arc, LazyLock},
    time::Duration,
};

#[cfg(test)]
mod tests;

const MAX_RESPONSE: usize = 16 * 1024 * 1024;
static CLIENT: LazyLock<reqwest::Result<Client>> = LazyLock::new(|| {
    Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(180))
        .build()
});

fn allowed(action: &str) -> bool {
    matches!(
        action,
        "state"
            | "discover"
            | "people"
            | "anibt"
            | "torrent"
            | "preview"
            | "save"
            | "seasons"
            | "saveSeasons"
            | "delete"
            | "toggle"
            | "refresh"
            | "backfill"
            | "interval"
            | "template"
            | "import"
            | "rollback"
            | "stop"
            | "startTask"
            | "deleteTask"
            | "retry"
            | "pause"
            | "start"
    )
}

fn failure(message: &str) -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [("cache-control", "no-store")],
        Json(json!({"detail":message})),
    )
        .into_response()
}

pub(super) fn routes(database: Arc<Database>) -> Router {
    Router::new()
        .route("/api/subscriptions/{action}", post(forward))
        .with_state(database)
}

async fn forward(
    State(database): State<Arc<Database>>,
    Path(action): Path<String>,
    Json(payload): Json<Value>,
) -> Response {
    if action == "details"
        && prefetch::enabled()
        && let Some(pool) = database.configured()
    {
        let result = tokio::time::timeout(
            Duration::from_secs(30),
            subscriptions::prepare::details(pool, &payload),
        )
        .await
        .ok()
        .flatten();
        return ([("cache-control", "no-store")], Json(result)).into_response();
    }
    if !allowed(&action) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let (Ok(endpoint), Ok(token)) = (
        env::var("MYMEDIA_SUBSCRIPTIONS_URL"),
        env::var("MYMEDIA_SUBSCRIPTIONS_TOKEN"),
    ) else {
        return failure("尚未连接订阅服务，请在片屿服务端配置地址和令牌");
    };
    relay(&endpoint, &token, &action, payload, &database).await
}

// These fields belong only to the authenticated service-to-service exchange.
// Scrub both directions, including nested error objects and reflected inputs.
fn scrub(value: &mut Value) -> bool {
    let mut changed = false;
    match value {
        Value::Object(map) => {
            for key in ["_readiness", "_deliveries", "_credits"] {
                changed |= map.remove(key).is_some();
            }
            for child in map.values_mut() {
                changed |= scrub(child);
            }
        }
        Value::Array(array) => {
            for child in array {
                changed |= scrub(child);
            }
        }
        _ => {}
    }
    changed
}

async fn relay(
    endpoint: &str,
    token: &str,
    action: &str,
    mut payload: Value,
    database: &Database,
) -> Response {
    let Ok(client) = &*CLIENT else {
        return failure("无法创建订阅连接");
    };
    scrub(&mut payload);
    if action == "save"
        && payload["show"]["kind"] == "av"
        && prefetch::enabled()
        && let Some(pool) = database.configured()
        && let Some(details) = subscriptions::prepare::details(pool, &payload["show"]).await
        && details["upcoming"].is_boolean()
    {
        payload["show"]["releaseDate"] = details["date"].clone();
    }
    let pool = database
        .configured()
        .filter(|_| action == "state" && payload.is_object());
    if pool.is_some() {
        payload["_readiness"] = Value::Bool(true);
    }
    let Ok(mut response) = client
        .post(format!("{}/api/{action}", endpoint.trim_end_matches('/')))
        .bearer_auth(token)
        .json(&payload)
        .send()
        .await
    else {
        return failure("无法连接订阅服务");
    };
    let status = response.status();
    let expected = response.content_length().unwrap_or_default();
    if expected > MAX_RESPONSE as u64 {
        return failure("订阅响应过大或不完整");
    }
    let mut bytes = Vec::with_capacity(expected as usize);
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) if bytes.len() + chunk.len() <= MAX_RESPONSE => {
                bytes.extend_from_slice(&chunk)
            }
            Ok(None) => break,
            _ => return failure("订阅响应过大或不完整"),
        }
    }
    let Ok(mut body) = serde_json::from_slice::<Value>(&bytes) else {
        return failure("订阅服务返回了无效响应");
    };
    let deliveries = body
        .as_object_mut()
        .and_then(|map| map.remove("_deliveries"));
    let mut changed = scrub(&mut body) || deliveries.is_some();
    if status.is_success()
        && action == "discover"
        && payload["kind"] == "movie"
        && prefetch::enabled()
        && let Some(pool) = database.configured()
    {
        let _ = tokio::time::timeout(
            Duration::from_secs(10),
            subscriptions::prepare::discover(pool, &mut body),
        )
        .await;
        changed = true;
    }
    if action == "state"
        && let Some(jobs) = body.get_mut("jobs").and_then(Value::as_object_mut)
    {
        for job in jobs.values_mut().filter_map(Value::as_object_mut) {
            changed |= job.remove("readiness").is_some();
        }
    }
    if status.is_success()
        && let (Some(pool), Some(proofs)) = (pool, deliveries)
    {
        subscriptions::annotate(pool, database.wake.file_changes.get(), &mut body, &proofs).await;
    }
    // Even a duplicate property hidden by JSON map decoding must not leak
    // receipts. Keep ordinary responses byte-for-byte when no key can match.
    if changed
        || std::str::from_utf8(&bytes).is_ok_and(|raw| {
            raw.contains("_credits")
                || raw.contains("_deliveries")
                || raw.contains("_readiness")
                || raw.contains("\\u")
        })
    {
        let Ok(encoded) = serde_json::to_vec(&body) else {
            return failure("订阅服务返回了无效响应");
        };
        bytes = encoded;
    }
    (
        status,
        [
            ("cache-control", "no-store"),
            ("content-type", "application/json"),
        ],
        bytes,
    )
        .into_response()
}
