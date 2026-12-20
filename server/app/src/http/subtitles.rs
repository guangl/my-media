use crate::{System, subtitles};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::get,
};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

pub(super) fn routes(system: Arc<System>) -> Router {
    Router::new()
        .route("/manage/subtitles/{library}", get(list).post(queue))
        .with_state(system)
}

type Response = Result<Json<Value>, (StatusCode, String)>;
fn error(e: connectrpc::ConnectError) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, e.to_string())
}
#[derive(Deserialize)]
struct Filter {
    item: Option<String>,
    #[serde(default)]
    work: String,
    #[serde(default)]
    season: String,
}

async fn list(
    State(system): State<Arc<System>>,
    Path(id): Path<String>,
    Query(filter): Query<Filter>,
) -> Response {
    subtitles::list(
        &mut system.conn().await.map_err(error)?,
        &id,
        filter.item.as_deref(),
        &filter.work,
        &filter.season,
    )
    .await
    .map(Json)
    .map_err(error)
}
async fn queue(
    State(system): State<Arc<System>>,
    Path(id): Path<String>,
    Query(filter): Query<Filter>,
    Json(r): Json<subtitles::Request>,
) -> Response {
    subtitles::queue(
        &mut system.conn().await.map_err(error)?,
        &id,
        r,
        &filter.work,
        &filter.season,
    )
    .await
    .map(Json)
    .map_err(error)
}
