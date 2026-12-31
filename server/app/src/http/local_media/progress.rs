use super::Indexed;
use crate::{
    infrastructure::db::Database,
    user::local_progress::{self, Outcome, Progress},
};
use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
};
use serde::Deserialize;
use std::sync::Arc;
use tokio::task::spawn_blocking;

type Reply = Result<(StatusCode, Json<Progress>), StatusCode>;

pub(super) async fn get(
    State(db): State<Arc<Database>>,
    Path((id, revision)): Path<(String, i64)>,
) -> Reply {
    handle(&db, &id, revision, None).await
}

// A plain Serde struct accepts an array of positional fields, too. Require
// named fields on the wire so a different key order cannot change the meaning.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Update {
    #[serde(flatten)]
    progress: Progress,
}

pub(super) async fn put(
    State(db): State<Arc<Database>>,
    Path((id, revision)): Path<(String, i64)>,
    body: Result<Json<Update>, JsonRejection>,
) -> Reply {
    let Json(change) = body.map_err(|_| StatusCode::BAD_REQUEST)?;
    handle(&db, &id, revision, Some(change.progress)).await
}

async fn handle(db: &Database, id: &str, revision: i64, change: Option<Progress>) -> Reply {
    let item = Indexed::load(db, id, revision, None, 0).await?;
    let fingerprint = spawn_blocking(move || {
        item.checked_extension()?;
        Ok::<_, StatusCode>(item.fingerprint)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)??;
    let mut conn = db
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    match local_progress::access(&mut conn, id, revision, &fingerprint, change)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
    {
        Outcome::Current(value) => Ok((StatusCode::OK, Json(value))),
        Outcome::Conflict(value) => Ok((StatusCode::CONFLICT, Json(value))),
        Outcome::Missing => Err(StatusCode::NOT_FOUND),
        Outcome::Invalid => Err(StatusCode::BAD_REQUEST),
    }
}
