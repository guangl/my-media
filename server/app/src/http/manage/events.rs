use crate::monitoring::metrics::events;
use crate::{monitoring::metrics, monitoring::updates, system::System};
use axum::{
    Json,
    body::Body,
    extract::State,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

pub(super) async fn release() -> impl IntoResponse {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(updates::report()),
    )
}

pub(super) async fn summary(State(system): State<Arc<System>>) -> Result<Json<Value>, StatusCode> {
    let mut c = system
        .database
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    metrics::summary(&mut c)
        .await
        .map(Json)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
}
pub(super) async fn read_events(
    State(system): State<Arc<System>>,
    axum::extract::Query(search): axum::extract::Query<events::Search>,
) -> Result<Json<Value>, StatusCode> {
    let mut c = system
        .database
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    events::read(&mut c, &search)
        .await
        .map(Json)
        .map_err(|_| StatusCode::BAD_REQUEST)
}
pub(super) async fn export(
    State(system): State<Arc<System>>,
    axum::extract::Query(mut search): axum::extract::Query<events::Search>,
) -> Result<Response, StatusCode> {
    search.before = 0;
    let mut page = events::read(
        &mut *system
            .database
            .conn()
            .await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?,
        &search,
    )
    .await
    .map_err(|_| StatusCode::BAD_REQUEST)?;
    let (tx, rx) = mpsc::channel::<std::io::Result<String>>(1);
    tokio::spawn(async move {
        while let Some(rows) = page["events"].as_array().filter(|rows| !rows.is_empty()) {
            let mut chunk = String::new();
            for row in rows {
                chunk.push_str(&row.to_string());
                chunk.push('\n');
            }
            if tx.send(Ok(chunk)).await.is_err() || rows.len() < 100 {
                break;
            }
            let Some(last) = rows.last().and_then(|row| row["id"].as_i64()) else {
                break;
            };
            search.before = last;
            let next = async {
                let mut c = system.database.conn().await?;
                events::read(&mut c, &search).await
            }
            .await;
            let Ok(result) = next else {
                let _ = tx.send(Err(std::io::Error::other("日志导出中断"))).await;
                break;
            };
            page = result;
        }
    });
    Ok((
        [
            (header::CONTENT_TYPE, "application/x-ndjson"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename*=UTF-8''%E7%89%87%E5%B1%BF-%E6%97%A5%E5%BF%97.ndjson",
            ),
        ],
        Body::from_stream(ReceiverStream::new(rx)),
    )
        .into_response())
}

pub(super) async fn diagnose(
    State(system): State<Arc<System>>,
    Json(()): Json<()>,
) -> Result<Json<Value>, StatusCode> {
    metrics::report::generate(&system.database, &system.budget)
        .await
        .map(Json)
        .ok_or(StatusCode::TOO_MANY_REQUESTS)
}

pub(super) async fn retention(
    State(system): State<Arc<System>>,
    Json(policy): Json<events::Policy>,
) -> Result<StatusCode, StatusCode> {
    let mut c = system
        .database
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    events::save(&mut c, policy)
        .await
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(StatusCode::NO_CONTENT)
}
