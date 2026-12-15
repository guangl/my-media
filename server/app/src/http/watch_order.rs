use crate::{System, catalog::watch_order, shelf::uuid};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::Value;
use std::sync::Arc;

pub(super) fn routes(system: Arc<System>) -> Router {
    Router::new()
        .route("/api/work-summary/{library}", post(summaries))
        .route("/api/watch-order/{item}", get(order))
        .with_state(system)
}

async fn summaries(
    State(s): State<Arc<System>>,
    Path(lib): Path<String>,
    Json(ids): Json<Vec<String>>,
) -> Result<Json<Value>, StatusCode> {
    if !watch_order::valid_page(&lib, &ids) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut c = s
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    watch_order::summaries(&mut c, lib, ids)
        .await
        .map(Json)
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)
}

async fn order(
    State(s): State<Arc<System>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    if !uuid(&id) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut c = s
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    watch_order::order(&mut c, id)
        .await
        .map(Json)
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)
}
