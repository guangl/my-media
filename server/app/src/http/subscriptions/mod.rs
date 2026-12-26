use axum::{
    Json,
    extract::Path,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use reqwest::{Client, redirect::Policy};
use serde_json::{Value, json};
use std::{env, sync::LazyLock, time::Duration};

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
            | "delete"
            | "toggle"
            | "refresh"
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

pub(super) async fn forward(Path(action): Path<String>, Json(payload): Json<Value>) -> Response {
    if !allowed(&action) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let (Ok(endpoint), Ok(token)) = (
        env::var("MYMEDIA_SUBSCRIPTIONS_URL"),
        env::var("MYMEDIA_SUBSCRIPTIONS_TOKEN"),
    ) else {
        return failure("尚未连接订阅服务，请在片屿服务端配置地址和令牌");
    };
    relay(&endpoint, &token, &action, &payload).await
}

async fn relay(endpoint: &str, token: &str, action: &str, payload: &Value) -> Response {
    let Ok(client) = &*CLIENT else {
        return failure("无法创建订阅连接");
    };
    let Ok(mut response) = client
        .post(format!("{}/api/{action}", endpoint.trim_end_matches('/')))
        .bearer_auth(token)
        .json(payload)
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
    // Retain the full parser's checks for invalid Unicode, number ranges and
    // nesting depth. Send the validated bytes without a second serialization.
    if serde_json::from_slice::<Value>(&bytes).is_err() {
        return failure("订阅服务返回了无效响应");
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
