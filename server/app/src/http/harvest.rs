use crate::{db::Database, metadata::harvest};
use axum::{
    Json, Router,
    extract::State,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use serde_json::Value;
use std::sync::Arc;

pub(super) fn routes(database: Arc<Database>) -> Router {
    Router::new()
        .route("/manage/harvest", post(command))
        .layer(axum::extract::DefaultBodyLimit::max(12 * 1024 * 1024))
        .with_state(database)
}
async fn command(State(database): State<Arc<Database>>, Json(v): Json<Value>) -> Response {
    let Ok(pool) = database.ready().await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let result = if v["action"] == "export" {
        harvest::archive(pool, &v).await.map(|bytes| {
            (
                [
                    (header::CONTENT_TYPE, "application/zip"),
                    (
                        header::CONTENT_DISPOSITION,
                        "attachment; filename=mymedia.zip",
                    ),
                ],
                bytes,
            )
                .into_response()
        })
    } else {
        harvest::command(pool, v)
            .await
            .map(|value| Json(value).into_response())
    };
    result.unwrap_or_else(|err| (StatusCode::BAD_REQUEST, err.to_string()).into_response())
}
