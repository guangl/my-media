use crate::{
    infrastructure::db::{self, Database, TextRow},
    metadata::harvest,
};
use axum::{
    Json, Router,
    body::Body,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use diesel::sql_query;
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::File,
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};
use tokio::time::Instant;
use tokio_util::io::ReaderStream;

const VALIDITY: Duration = Duration::from_secs(60);
static DOWNLOADS: LazyLock<Mutex<HashMap<String, (Instant, File)>>> = LazyLock::new(Mutex::default);

async fn attachment(file: File) -> Response {
    let file = tokio::fs::File::from_std(file);
    let Ok(meta) = file.metadata().await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    (
        [
            (header::CONTENT_TYPE, "application/zip"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename*=UTF-8''%E7%89%87%E5%B1%BF.zip",
            ),
            (header::CACHE_CONTROL, "no-store"),
        ],
        [(header::CONTENT_LENGTH, meta.len().to_string())],
        Body::from_stream(ReaderStream::new(file)),
    )
        .into_response()
}

async fn download(Path(ticket): Path<String>) -> Response {
    let item = DOWNLOADS.lock().unwrap().remove(&ticket);
    match item {
        Some((expires, file)) if Instant::now() < expires => attachment(file).await,
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn prepare(pool: &db::Db, v: Value) -> db::Result<Response> {
    let deferred = v["download"] == true;
    let file = harvest::archive(pool, v).await?;
    if !deferred {
        return Ok(attachment(file).await);
    }
    let ticket = sql_query("SELECT gen_random_uuid()::text AS data")
        .get_result::<TextRow>(&mut *db::connection(pool).await?)
        .await
        .map_err(db::offline)?
        .data;
    let expires = Instant::now() + VALIDITY;
    let mut downloads = DOWNLOADS.lock().unwrap();
    if downloads.len() >= 4 {
        return Err(db::invalid("待下载文件过多，请稍后再试"));
    }
    downloads.insert(ticket.clone(), (expires, file));
    let response = (
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"ticket":ticket})),
    )
        .into_response();
    tokio::spawn(async move {
        tokio::time::sleep_until(expires).await;
        DOWNLOADS.lock().unwrap().remove(&ticket);
    });
    Ok(response)
}

pub(super) fn routes(database: Arc<Database>) -> Router {
    Router::new()
        .route("/manage/harvest", post(command))
        .route(
            "/manage/harvest/download/{ticket}",
            get(download).head(StatusCode::METHOD_NOT_ALLOWED),
        )
        .layer(axum::extract::DefaultBodyLimit::max(12 * 1024 * 1024))
        .with_state(database)
}
async fn command(State(database): State<Arc<Database>>, Json(v): Json<Value>) -> Response {
    let Ok(pool) = database.ready().await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let result = if v["action"] == "export" {
        prepare(pool, v).await
    } else {
        harvest::command(pool, v)
            .await
            .map(|value| Json(value).into_response())
    };
    result.unwrap_or_else(|err| (StatusCode::BAD_REQUEST, err.to_string()).into_response())
}
