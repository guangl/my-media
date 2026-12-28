use crate::{
    infrastructure::{accepts_gzip, db::Database},
    library::prefetch,
    subscriptions,
    tasks::subscription_prefetch,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use flate2::{Compression, write::GzEncoder};
use serde_json::{Value, json};
use std::{io::Write, sync::Arc, time::Duration};

#[cfg(test)]
#[path = "../../../../tests/app/http/subscriptions/tests.rs"]
mod tests;

fn allowed(action: &str) -> bool {
    matches!(
        action,
        "state"
            | "quality"
            | "discover"
            | "subscribe"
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
        .route("/api/subscriptions/collection", post(collection))
        .route("/api/subscriptions/{action}", post(forward))
        .with_state(database)
}

async fn collection(
    State(database): State<Arc<Database>>,
    Json(input): Json<subscriptions::collections::Request>,
) -> Response {
    match subscriptions::collections::handle(&database, input).await {
        Ok(result) => ([("cache-control", "no-store")], Json(result)).into_response(),
        Err(reason) => failure(reason),
    }
}

async fn forward(
    State(database): State<Arc<Database>>,
    Path(action): Path<String>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Response {
    if let Some(reason) = subscription_core::reject_legacy(&payload) {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail":reason}))).into_response();
    }
    if action == "details"
        && prefetch::enabled()
        && let Some(pool) = database.configured()
    {
        let result = tokio::time::timeout(
            Duration::from_secs(30),
            subscription_prefetch::details(pool, &payload),
        )
        .await
        .ok()
        .flatten();
        let result = result.or_else(|| subscriptions::host::local()?.saved_details(&payload));
        return ([("cache-control", "no-store")], Json(result)).into_response();
    }
    if !allowed(&action) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some((endpoint, token)) = subscriptions::endpoint() else {
        return failure("尚未启用订阅，请配置主服务订阅状态文件或远程订阅服务");
    };
    relay(
        &endpoint,
        &token,
        &action,
        payload,
        &database,
        accepts_gzip(&headers),
    )
    .await
}

// These fields belong only to the authenticated service-to-service exchange.
// Scrub both directions, including nested error objects and reflected inputs.
fn scrub(value: &mut Value) -> bool {
    let mut changed = false;
    match value {
        Value::Object(map) => {
            for key in ["_readiness", "_deliveries", "_credits", "_movie"] {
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
    gzip: bool,
) -> Response {
    scrub(&mut payload);
    let mut rescan = None;
    if action == "quality" {
        if !matches!(
            payload["op"].as_str(),
            Some("upgrade" | "restore" | "cancel" | "status")
        ) {
            return StatusCode::NOT_FOUND.into_response();
        }
        let Some(pool) = database.configured() else {
            return failure("媒体库未连接");
        };
        match subscriptions::quality::bind(pool, &payload).await {
            Ok((bound, path)) => {
                if matches!(bound["op"].as_str(), Some("restore")) {
                    rescan = Some(path);
                }
                payload = bound;
            }
            Err(reason) => return failure(reason),
        }
    }
    let pool = database
        .configured()
        .filter(|_| action == "state" && payload.is_object());
    if pool.is_some() {
        payload["_readiness"] = Value::Bool(true);
    }
    let subscriptions::Reply {
        value: mut body,
        raw,
    } = match subscriptions::execute(endpoint, token, action, &payload, Duration::from_secs(180))
        .await
    {
        Ok(json) => json,
        Err((status, detail)) => {
            return (
                status,
                [("cache-control", "no-store")],
                Json(json!({"detail":detail})),
            )
                .into_response();
        }
    };
    if let Some(path) = rescan
        && let Some(changes) = database.wake.file_changes.get()
    {
        let _ = changes.try_send(path);
    }
    let deliveries = body
        .as_object_mut()
        .and_then(|map| map.remove("_deliveries"));
    let mut changed = scrub(&mut body) || deliveries.is_some();
    if action == "discover"
        && matches!(payload["kind"].as_str(), Some("movie" | "series"))
        && prefetch::enabled()
        && let Some(pool) = database.configured()
    {
        let _ = tokio::time::timeout(
            Duration::from_secs(10),
            subscription_prefetch::discover(pool, &mut body),
        )
        .await;
        changed = true;
    }
    if action == "state"
        && let Some(jobs) = body.get_mut("jobs").and_then(Value::as_object_mut)
    {
        for job in jobs.values_mut().filter_map(Value::as_object_mut) {
            changed |= job.remove("movieId").is_some();
            changed |= job.remove("readiness").is_some();
        }
    }
    if let (Some(pool), Some(proofs)) = (pool, deliveries) {
        subscription_prefetch::annotate(&mut body);
        subscriptions::annotate(pool, database.wake.file_changes.get(), &mut body, &proofs).await;
    }
    // Even a duplicate property hidden by JSON map decoding must not leak
    // receipts. Keep ordinary responses byte-for-byte when no key can match.
    let bytes = match raw {
        Some(raw)
            if !changed
                && !raw.contains("_movie")
                && !raw.contains("_credits")
                && !raw.contains("_deliveries")
                && !raw.contains("_readiness")
                && !raw.contains("\\u") =>
        {
            raw.into_bytes()
        }
        _ => body.to_string().into_bytes(),
    };
    respond(bytes, action == "state", gzip)
}

fn respond(bytes: Vec<u8>, state: bool, gzip: bool) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    if state {
        headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
        // Bound synchronous work even for large imported libraries.
        if gzip && (4096..=512 * 1024).contains(&bytes.len()) {
            let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
            if encoder.write_all(&bytes).is_ok()
                && let Ok(compressed) = encoder.finish()
                && compressed.len() < bytes.len()
            {
                headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
                return (headers, compressed).into_response();
            }
        }
    }
    (headers, bytes).into_response()
}
