use crate::{
    infrastructure::db::Database,
    ingestion::files,
    ingestion::files::{deep, duplicates, periodic},
    library::catalog::versions,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use connectrpc::ErrorCode;
use serde_json::Value;
use std::sync::Arc;

pub(super) fn routes(database: Arc<Database>) -> Router {
    Router::new()
        .route(
            "/manage/versions/{id}",
            get(version_list).post(change_versions),
        )
        .route("/manage/files/{id}", get(history).post(preview))
        .route("/manage/files/{id}/execute", post(execute))
        .route("/manage/files/{id}/undo/{token}", post(undo))
        .route("/manage/duplicates/{id}", get(report).post(hash_next))
        .route(
            "/manage/deep/{id}/schedule",
            get(schedule).post(save_schedule),
        )
        .route("/manage/deep/{id}", get(deep_list).post(submit))
        .with_state(database)
}
type Reply = Result<Json<Value>, (StatusCode, String)>;
fn bad(e: connectrpc::ConnectError) -> (StatusCode, String) {
    let status = match e.code {
        ErrorCode::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        ErrorCode::DataLoss => StatusCode::BAD_GATEWAY,
        _ => StatusCode::BAD_REQUEST,
    };
    (status, e.to_string())
}
async fn history(State(s): State<Arc<Database>>, Path(id): Path<String>) -> Reply {
    let mut c = s.conn().await.map_err(bad)?;
    files::history(&mut c, &id).await.map(Json).map_err(bad)
}
async fn preview(
    State(s): State<Arc<Database>>,
    Path(id): Path<String>,
    Json(intent): Json<files::Intent>,
) -> Reply {
    files::preview(s.ready().await.map_err(bad)?, &id, intent)
        .await
        .map(Json)
        .map_err(bad)
}
async fn undo(
    State(s): State<Arc<Database>>,
    Path((id, token)): Path<(String, String)>,
    Json(_): Json<Value>,
) -> Reply {
    files::undo(s.ready().await.map_err(bad)?, &id, token)
        .await
        .map(Json)
        .map_err(bad)
}
async fn execute(
    State(s): State<Arc<Database>>,
    Path(id): Path<String>,
    Json(r): Json<files::Confirm>,
) -> Reply {
    files::execute(s.ready().await.map_err(bad)?, id, r)
        .await
        .map(Json)
        .map_err(bad)
}

async fn report(
    State(s): State<Arc<Database>>,
    Path(id): Path<String>,
    axum::extract::Query(page): axum::extract::Query<duplicates::Page>,
) -> Reply {
    duplicates::report(s.ready().await.map_err(bad)?, &id, page)
        .await
        .map(Json)
        .map_err(bad)
}
async fn hash_next(
    State(s): State<Arc<Database>>,
    Path(id): Path<String>,
    Json(action): Json<duplicates::Request>,
) -> Reply {
    duplicates::next(s.ready().await.map_err(bad)?, &id, action)
        .await
        .map(Json)
        .map_err(bad)
}

async fn deep_list(State(s): State<Arc<Database>>, Path(id): Path<String>) -> Reply {
    deep::list(&mut *s.conn().await.map_err(bad)?, &id)
        .await
        .map(Json)
        .map_err(bad)
}
async fn submit(
    State(s): State<Arc<Database>>,
    Path(id): Path<String>,
    Json(request): Json<deep::Request>,
) -> Reply {
    deep::submit(&mut *s.conn().await.map_err(bad)?, &id, request)
        .await
        .map(Json)
        .map_err(bad)
}

async fn schedule(State(s): State<Arc<Database>>, Path(id): Path<String>) -> Reply {
    periodic::get(&mut *s.conn().await.map_err(bad)?, &id)
        .await
        .map(Json)
        .map_err(bad)
}
async fn save_schedule(
    State(s): State<Arc<Database>>,
    Path(id): Path<String>,
    Json(r): Json<periodic::Schedule>,
) -> Reply {
    periodic::save(&mut *s.conn().await.map_err(bad)?, &id, r)
        .await
        .map(Json)
        .map_err(bad)
}

async fn version_list(
    State(s): State<Arc<Database>>,
    Path(id): Path<String>,
    Query(q): Query<versions::Options>,
) -> Reply {
    versions::read(&mut *s.conn().await.map_err(bad)?, &id, q)
        .await
        .map(Json)
        .map_err(bad)
}
async fn change_versions(
    State(s): State<Arc<Database>>,
    Path(id): Path<String>,
    Json(r): Json<versions::Change>,
) -> Reply {
    versions::change(&mut *s.conn().await.map_err(bad)?, &id, r)
        .await
        .map(Json)
        .map_err(bad)
}
