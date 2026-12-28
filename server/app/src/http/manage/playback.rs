use super::bad_request;
use crate::playback::live;
use crate::{media::segments, system::System};
use axum::{
    Json,
    extract::{Path, State},
    http::{StatusCode, header},
    response::IntoResponse,
};
use serde_json::Value;
use std::sync::Arc;

// Measure the LAN before choosing a version, without creating a playback
// session or reading user media. All callers share one immutable buffer.
pub(super) async fn network_sample() -> impl IntoResponse {
    static SAMPLE: &[u8] = &[0; 1024 * 1024];
    (
        [
            (header::CACHE_CONTROL, "private, no-store, no-transform"),
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CONTENT_ENCODING, "identity"),
        ],
        SAMPLE,
    )
}

pub(super) async fn playing(State(system): State<Arc<System>>) -> Result<Json<Value>, StatusCode> {
    let mut c = system
        .database
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    live::list(&mut c)
        .await
        .map(Json)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
}
pub(super) async fn stop(Path(id): Path<String>, Json(_): Json<serde_json::Value>) -> StatusCode {
    if live::terminate(&id) {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    }
}

pub(super) async fn skip_defaults(
    State(s): State<Arc<System>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    segments::defaults(&mut *s.database.conn().await.map_err(bad_request)?, None)
        .await
        .map(Json)
        .map_err(bad_request)
}
pub(super) async fn save_skip_defaults(
    State(s): State<Arc<System>>,
    Json(policy): Json<segments::Defaults>,
) -> Result<Json<Value>, (StatusCode, String)> {
    segments::defaults(
        &mut *s.database.conn().await.map_err(bad_request)?,
        Some(policy),
    )
    .await
    .map(Json)
    .map_err(bad_request)
}

pub(super) async fn segment_list(
    State(s): State<Arc<System>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    segments::read(s.database.conn().await.map_err(bad_request)?, &id)
        .await
        .map(Json)
        .map_err(bad_request)
}
pub(super) async fn edit_segment(
    State(s): State<Arc<System>>,
    Path(id): Path<String>,
    Json(r): Json<segments::Request>,
) -> Result<Json<Value>, (StatusCode, String)> {
    segments::write(&mut *s.database.conn().await.map_err(bad_request)?, &id, r)
        .await
        .map(Json)
        .map_err(bad_request)
}
