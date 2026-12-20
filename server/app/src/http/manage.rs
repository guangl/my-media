use crate::jobs::background;
use crate::library::manage;
use crate::metrics::events;
use crate::mymedia::v1::{CatalogRequest, FieldValue};
use crate::playback::live;
use crate::{
    System, appearance,
    catalog::{collections, inventory},
    metrics, segments, updates,
};
use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::get,
};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

pub(super) fn routes(system: Arc<System>) -> Router {
    Router::new()
        .route(
            "/manage/maintenance",
            get(super::maintenance::read).post(super::maintenance::write),
        )
        .route("/manage/apprise", get(read_apprise).post(write_apprise))
        .route(
            "/manage/background",
            get(background_tasks).post(update_limit),
        )
        .route(
            "/api/appearance",
            get(appearance_read).post(appearance_write),
        )
        .route(
            "/manage/segments/{id}",
            get(segment_list).post(edit_segment),
        )
        .route(
            "/manage/collections/{lib}",
            get(collections_list).post(edit_collection),
        )
        .route("/api/network-sample", get(network_sample))
        .route("/manage/connections", get(connections))
        .route("/manage/prioritize/{lib}", axum::routing::post(prioritize))
        .route("/manage/directories", get(directories))
        .route("/manage/playback", get(playing))
        .route("/manage/playback/{session}/stop", axum::routing::post(stop))
        .route("/manage/library/{library}", get(library).post(modify))
        .route("/manage/cover/{library}", get(cover))
        .route("/manage/events", get(read_events).post(retention))
        .route("/manage/events/export", get(export))
        .route("/manage/diagnostics", axum::routing::post(diagnose))
        .route("/manage/release", get(release))
        .route(
            "/manage/runtime",
            get(async || Json(metrics::runtime().await)),
        )
        .route("/manage/summary", get(summary))
        .route(
            "/manage/skip-defaults",
            get(skip_defaults).post(save_skip_defaults),
        )
        .route("/manage/catalog-filters/{library}", get(catalog_filters))
        .route("/manage/episodes/{library}", get(episodes).post(correct))
        .with_state(system)
}

// Measure the LAN before choosing a version, without creating a playback
// session or reading user media. All callers share one immutable buffer.
async fn network_sample() -> impl IntoResponse {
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

async fn release() -> impl IntoResponse {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(updates::report()),
    )
}

async fn summary(State(system): State<Arc<System>>) -> Result<Json<Value>, StatusCode> {
    let mut c = system
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    metrics::summary(&mut c)
        .await
        .map(Json)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct FilterScope {
    query: String,
    work: String,
    season: String,
}

async fn catalog_filters(
    State(system): State<Arc<System>>,
    Path(library_id): Path<String>,
    Query(scope): Query<FilterScope>,
) -> Result<Json<Vec<Value>>, (StatusCode, String)> {
    let criteria = [("workKey", scope.work), ("season", scope.season)]
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(key, value)| FieldValue {
            key: key.into(),
            value,
            ..Default::default()
        })
        .collect();
    let request = CatalogRequest {
        library_id,
        query: scope.query,
        criteria,
        ..Default::default()
    };
    crate::catalog::filters(
        system.ready().await.map_err(segment_error)?,
        &system.search,
        request,
    )
    .await
    .map(Json)
    .map_err(segment_error)
}

async fn episodes(
    State(system): State<Arc<System>>,
    Path(lib): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    let mut c = system
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    inventory::read(&mut c, &lib)
        .await
        .map(Json)
        .map_err(|_| StatusCode::BAD_REQUEST)
}
async fn correct(
    State(system): State<Arc<System>>,
    Path(lib): Path<String>,
    Json(change): Json<inventory::Correction>,
) -> Result<StatusCode, StatusCode> {
    let mut c = system
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    inventory::correct(&mut c, &lib, change)
        .await
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn library(
    State(system): State<Arc<System>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    let mut c = system
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    manage::info(&mut c, &id)
        .await
        .map(Json)
        .map_err(|_| StatusCode::NOT_FOUND)
}
async fn modify(
    State(system): State<Arc<System>>,
    Path(id): Path<String>,
    Json(input): Json<manage::Request>,
) -> Result<StatusCode, (StatusCode, String)> {
    let mut c = system
        .conn()
        .await
        .map_err(|_| (StatusCode::SERVICE_UNAVAILABLE, "无法连接数据库".into()))?;
    manage::change(&mut c, &id, input)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}
async fn cover(
    State(system): State<Arc<System>>,
    Path(id): Path<String>,
) -> Result<Response, StatusCode> {
    let mut c = system
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let (kind, data) = manage::cover(&mut c, &id)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    if let Some(data) = data {
        let mime = if data.starts_with(b"\x89PNG") {
            "image/png"
        } else {
            "image/jpeg"
        };
        Ok((
            [
                (header::CONTENT_TYPE, mime),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            data,
        )
            .into_response())
    } else {
        Ok(Redirect::temporary(&format!("/art/{kind}.svg")).into_response())
    }
}

async fn playing(State(system): State<Arc<System>>) -> Result<Json<Value>, StatusCode> {
    let mut c = system
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    live::list(&mut c)
        .await
        .map(Json)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
}
async fn stop(Path(id): Path<String>, Json(_): Json<serde_json::Value>) -> StatusCode {
    if live::terminate(&id) {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    }
}

async fn read_events(
    State(system): State<Arc<System>>,
    axum::extract::Query(search): axum::extract::Query<events::Search>,
) -> Result<Json<Value>, StatusCode> {
    let mut c = system
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    events::read(&mut c, &search)
        .await
        .map(Json)
        .map_err(|_| StatusCode::BAD_REQUEST)
}
async fn export(
    State(system): State<Arc<System>>,
    axum::extract::Query(mut search): axum::extract::Query<events::Search>,
) -> Result<Response, StatusCode> {
    search.before = 0;
    let mut page = events::read(
        &mut system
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
                let mut c = system.conn().await?;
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
                "attachment; filename=mymedia-events.ndjson",
            ),
        ],
        Body::from_stream(ReceiverStream::new(rx)),
    )
        .into_response())
}

async fn diagnose(
    State(system): State<Arc<System>>,
    Json(()): Json<()>,
) -> Result<Json<Value>, StatusCode> {
    metrics::report::generate(&system)
        .await
        .map(Json)
        .ok_or(StatusCode::TOO_MANY_REQUESTS)
}

async fn retention(
    State(system): State<Arc<System>>,
    Json(policy): Json<events::Policy>,
) -> Result<StatusCode, StatusCode> {
    let mut c = system
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    events::save(&mut c, policy)
        .await
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn collections_list(
    State(system): State<Arc<System>>,
    Path(lib): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    let mut c = system
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    collections::read(&mut c, &lib)
        .await
        .map(Json)
        .map_err(|_| StatusCode::BAD_REQUEST)
}
async fn edit_collection(
    State(system): State<Arc<System>>,
    Path(lib): Path<String>,
    Json(input): Json<collections::Request>,
) -> Result<StatusCode, (StatusCode, String)> {
    let mut c = system
        .conn()
        .await
        .map_err(|_| (StatusCode::SERVICE_UNAVAILABLE, "服务不可用".into()))?;
    collections::change(&mut c, &lib, input)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn skip_defaults(State(s): State<Arc<System>>) -> Result<Json<Value>, (StatusCode, String)> {
    segments::defaults(&mut s.conn().await.map_err(segment_error)?, None)
        .await
        .map(Json)
        .map_err(segment_error)
}
async fn save_skip_defaults(
    State(s): State<Arc<System>>,
    Json(policy): Json<segments::Defaults>,
) -> Result<Json<Value>, (StatusCode, String)> {
    segments::defaults(&mut s.conn().await.map_err(segment_error)?, Some(policy))
        .await
        .map(Json)
        .map_err(segment_error)
}

async fn segment_list(
    State(s): State<Arc<System>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    segments::read(s.conn().await.map_err(segment_error)?, &id)
        .await
        .map(Json)
        .map_err(segment_error)
}
async fn edit_segment(
    State(s): State<Arc<System>>,
    Path(id): Path<String>,
    Json(r): Json<segments::Request>,
) -> Result<Json<Value>, (StatusCode, String)> {
    segments::write(&mut s.conn().await.map_err(segment_error)?, &id, r)
        .await
        .map(Json)
        .map_err(segment_error)
}
fn segment_error(e: connectrpc::ConnectError) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, e.to_string())
}

async fn appearance_read(State(s): State<Arc<System>>) -> Result<Response, StatusCode> {
    appearance_response(&s, None).await
}
async fn appearance_write(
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

async fn prioritize(
    State(s): State<Arc<System>>,
    Path(lib): Path<String>,
    Json(key): Json<String>,
) -> Result<Json<usize>, (StatusCode, String)> {
    crate::catalog::prioritize(&mut s.conn().await.map_err(segment_error)?, &lib, &key)
        .await
        .map(Json)
        .map_err(segment_error)
}
async fn background_tasks(
    Query(page): Query<background::Page>,
    State(s): State<Arc<System>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    background::dashboard(&mut s.conn().await.map_err(segment_error)?, None, page)
        .await
        .map(Json)
        .map_err(segment_error)
}
async fn update_limit(
    State(s): State<Arc<System>>,
    Json(policy): Json<background::Policy>,
) -> Result<Json<Value>, (StatusCode, String)> {
    background::dashboard(
        &mut s.conn().await.map_err(segment_error)?,
        Some(policy),
        background::Page::default(),
    )
    .await
    .map(Json)
    .map_err(segment_error)
}

#[derive(serde::Deserialize)]
struct DirectoryRequest {
    path: Option<String>,
}

async fn directories(
    State(system): State<Arc<System>>,
    Query(request): Query<DirectoryRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    system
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

async fn connections(State(system): State<Arc<System>>) -> Result<impl IntoResponse, StatusCode> {
    let mut conn = system
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let info = crate::db::connection_info(&mut conn)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(([(header::CACHE_CONTROL, "private, no-store")], Json(info)))
}

async fn read_apprise(
    State(system): State<Arc<System>>,
) -> Result<Json<Value>, (StatusCode, &'static str)> {
    apprise(system, None).await
}
async fn write_apprise(
    State(system): State<Arc<System>>,
    Json(change): Json<crate::notifications::Change>,
) -> Result<Json<Value>, (StatusCode, &'static str)> {
    apprise(system, Some(change)).await
}
async fn apprise(
    system: Arc<System>,
    change: Option<crate::notifications::Change>,
) -> Result<Json<Value>, (StatusCode, &'static str)> {
    if system.pool.get().is_none() {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "服务未初始化"));
    }
    crate::notifications::manage(change)
        .await
        .map(Json)
        .map_err(|msg| (StatusCode::BAD_REQUEST, msg))
}
