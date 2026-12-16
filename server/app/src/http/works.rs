use crate::{System, catalog::works, shelf::uuid};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use serde_json::Value;
use std::sync::Arc;

pub(super) fn routes(system: Arc<System>) -> Router {
    Router::new()
        .route("/api/works", post(list))
        .route("/api/works/{item}", post(edit))
        .with_state(system)
}

async fn list(
    State(s): State<Arc<System>>,
    Json(q): Json<works::Query>,
) -> Result<Json<Value>, StatusCode> {
    if !q.valid() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let pool = s
        .ready()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    works::read(pool, &s.search, q)
        .await
        .map(Json)
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)
}

async fn edit(
    State(s): State<Arc<System>>,
    Path(id): Path<String>,
    Json(edit): Json<works::Edit>,
) -> Result<StatusCode, StatusCode> {
    if !uuid(&id) || !edit.valid() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut c = s
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    match works::edit(&mut c, id, edit).await {
        Some(true) => Ok(StatusCode::NO_CONTENT),
        Some(false) => Err(StatusCode::NOT_FOUND),
        None => Err(StatusCode::INTERNAL_SERVER_ERROR),
    }
}
