use crate::{
    infrastructure::db::Database,
    metadata::{actresses, people},
};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

pub(super) fn routes(database: Arc<Database>) -> Router {
    Router::new()
        .route("/api/actresses/portrait", get(portrait))
        .route("/api/people", get(search))
        .route("/api/people/{id}", get(profile))
        .with_state(database)
}

#[derive(Deserialize)]
struct Search {
    name: String,
}

async fn search(
    State(s): State<Arc<Database>>,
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
    people::search(pool, name)
        .await
        .map(Json)
        .map_err(|_| StatusCode::BAD_GATEWAY)
}

async fn profile(
    State(s): State<Arc<Database>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    if !crate::library::providers::valid_person(&id) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let pool = s
        .ready()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    people::profile(pool, &id)
        .await
        .map(Json)
        .map_err(|_| StatusCode::BAD_GATEWAY)
}

#[derive(Deserialize)]
struct Portrait {
    id: Option<String>,
    name: Option<String>,
}

async fn portrait(
    State(s): State<Arc<Database>>,
    Query(q): Query<Portrait>,
) -> Result<Json<Value>, StatusCode> {
    let (id, name) = match (q.id, q.name) {
        (Some(id), None) if crate::infrastructure::db::uuid(&id) => (Some(id), None),
        (None, Some(name))
            if !name.trim().is_empty() && name.len() <= 300 && !name.contains(char::is_control) =>
        {
            (None, Some(name))
        }
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    let pool = s
        .ready()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let photo = actresses::portrait(pool, id, name)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Json(serde_json::json!({"photo":photo})))
}
