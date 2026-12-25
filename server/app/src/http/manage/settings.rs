use super::bad_request;
use crate::background;
use crate::{appearance, system::System};
use axum::{
    Json,
    extract::{Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::Value;
use std::sync::Arc;

pub(super) async fn appearance_read(State(s): State<Arc<System>>) -> Result<Response, StatusCode> {
    appearance_response(&s, None).await
}
pub(super) async fn appearance_write(
    State(s): State<Arc<System>>,
    Json(change): Json<appearance::Update>,
) -> Result<Response, StatusCode> {
    appearance_response(&s, Some(change)).await
}
async fn appearance_response(
    s: &System,
    change: Option<appearance::Update>,
) -> Result<Response, StatusCode> {
    let mut c = s
        .database
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let result = appearance::load(&mut c, change)
        .await
        .map_err(|e| match e {
            appearance::Failure::Conflict => StatusCode::CONFLICT,
            appearance::Failure::Invalid => StatusCode::BAD_REQUEST,
            appearance::Failure::Database => StatusCode::SERVICE_UNAVAILABLE,
        })?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(result)).into_response())
}

pub(super) async fn background_tasks(
    Query(page): Query<background::Page>,
    State(s): State<Arc<System>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    background::dashboard(
        &mut s.database.conn().await.map_err(bad_request)?,
        None,
        page,
    )
    .await
    .map(Json)
    .map_err(bad_request)
}
pub(super) async fn update_limit(
    State(s): State<Arc<System>>,
    Json(policy): Json<background::Policy>,
) -> Result<Json<Value>, (StatusCode, String)> {
    background::dashboard(
        &mut s.database.conn().await.map_err(bad_request)?,
        Some(policy),
        background::Page::default(),
    )
    .await
    .map(Json)
    .map_err(bad_request)
}

#[derive(serde::Deserialize)]
pub(super) struct DirectoryRequest {
    path: Option<String>,
}

pub(super) async fn directories(
    State(system): State<Arc<System>>,
    Query(request): Query<DirectoryRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    system
        .database
        .ready()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let listing = crate::library::directories(request.path)
        .await
        .map_err(|_| StatusCode::FORBIDDEN)?;
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(listing),
    ))
}

pub(super) async fn connections(
    State(system): State<Arc<System>>,
) -> Result<impl IntoResponse, StatusCode> {
    let mut conn = system
        .database
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let mut info = crate::db::connection_info(&mut conn)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    info["redisManaged"] = serde_json::Value::Bool(crate::services::managed_redis().is_some());
    info["redisEnabled"] =
        serde_json::Value::Bool(std::env::var("MYMEDIA_CACHE_CANDIDATES").as_deref() == Ok("1"));
    Ok(([(header::CACHE_CONTROL, "private, no-store")], Json(info)))
}

pub(super) async fn read_apprise(
    State(system): State<Arc<System>>,
) -> Result<Json<Value>, (StatusCode, &'static str)> {
    apprise(system, None).await
}
pub(super) async fn write_apprise(
    State(system): State<Arc<System>>,
    Json(change): Json<crate::notifications::Change>,
) -> Result<Json<Value>, (StatusCode, &'static str)> {
    apprise(system, Some(change)).await
}
pub(super) async fn apprise(
    system: Arc<System>,
    change: Option<crate::notifications::Change>,
) -> Result<Json<Value>, (StatusCode, &'static str)> {
    if system.database.configured().is_none() {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "服务未初始化"));
    }
    crate::notifications::manage(change)
        .await
        .map(Json)
        .map_err(|msg| (StatusCode::BAD_REQUEST, msg))
}
