use crate::{infrastructure::db::Database, subtitles};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::get,
};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

pub(super) fn routes(database: Arc<Database>) -> Router {
    Router::new()
        .route("/manage/subtitles/{library}", get(list).post(queue))
        .with_state(database)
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
    State(database): State<Arc<Database>>,
    Path(id): Path<String>,
    Query(filter): Query<Filter>,
) -> Response {
    subtitles::list(
        &mut *database.conn().await.map_err(error)?,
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
    State(database): State<Arc<Database>>,
    Path(id): Path<String>,
    Query(filter): Query<Filter>,
    Json(r): Json<subtitles::Request>,
) -> Response {
    subtitles::queue(
        &mut *database.conn().await.map_err(error)?,
        &id,
        r,
        &filter.work,
        &filter.season,
    )
    .await
    .map(Json)
    .map_err(error)
}
