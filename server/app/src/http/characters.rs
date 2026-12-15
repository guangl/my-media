use crate::{
    System,
    metadata::{characters, people},
};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

pub(super) fn routes(system: Arc<System>) -> Router {
    Router::new()
        .route("/api/characters", get(search))
        .route("/api/characters/{id}", get(profile))
        .route("/api/characters/subject/{id}", get(cast))
        .with_state(system)
}

#[derive(Deserialize)]
struct Search {
    name: String,
}

async fn search(
    State(s): State<Arc<System>>,
    Query(q): Query<Search>,
) -> Result<Json<Value>, StatusCode> {
    let name = q.name.trim();
    if name.is_empty() || name.len() > 300 || name.contains(char::is_control) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let pool = s
        .ready()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    characters::search(pool, name)
        .await
        .map(Json)
        .map_err(|_| StatusCode::BAD_GATEWAY)
}

async fn profile(
    State(s): State<Arc<System>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    if !people::valid(&id) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let pool = s
        .ready()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    characters::profile(pool, &id)
        .await
        .map(Json)
        .map_err(|_| StatusCode::BAD_GATEWAY)
}

async fn cast(
    State(s): State<Arc<System>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    if !people::valid(&id) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let pool = s
        .ready()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    characters::cast(pool, &id)
        .await
        .map(Json)
        .map_err(|_| StatusCode::BAD_GATEWAY)
}
