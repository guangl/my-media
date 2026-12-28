use axum::{
    Json,
    extract::Path,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use reqwest::{Client, redirect::Policy};
use serde_json::{Value, json};
use std::{env, time::Duration};

#[cfg(test)]
mod tests;

fn allowed(action: &str) -> bool {
    matches!(
        action,
        "state"
            | "discover"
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
    let Ok(client) = Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(180))
        .build()
    else {
        return failure("无法创建订阅连接");
    };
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
    let mut bytes = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) if bytes.len() + chunk.len() <= 16 * 1024 * 1024 => bytes.extend(chunk),
            Ok(None) => break,
            _ => return failure("订阅响应过大或不完整"),
        }
    }
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(value) => (status, [("cache-control", "no-store")], Json(value)).into_response(),
        Err(_) => failure("订阅服务返回了无效响应"),
    }
}
