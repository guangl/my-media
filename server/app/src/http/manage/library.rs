use super::bad_request;
use crate::library::manage;
use crate::mymedia::v1::{CatalogRequest, FieldValue};
use crate::{
    library::catalog::{collections, inventory},
    system::System,
};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct FilterScope {
    query: String,
    work: String,
    season: String,
}

pub(super) async fn catalog_filters(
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
    crate::library::catalog::filters(
        system.database.ready().await.map_err(bad_request)?,
        &system.search,
        request,
    )
    .await
    .map(Json)
    .map_err(bad_request)
}

pub(super) async fn episodes(
    State(system): State<Arc<System>>,
    Path(lib): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    let mut c = system
        .database
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    inventory::read(&mut c, &lib)
        .await
        .map(Json)
        .map_err(|_| StatusCode::BAD_REQUEST)
}
pub(super) async fn correct(
    State(system): State<Arc<System>>,
    Path(lib): Path<String>,
    Json(change): Json<inventory::Correction>,
) -> Result<StatusCode, StatusCode> {
    let mut c = system
        .database
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    inventory::correct(&mut c, &lib, change)
        .await
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn library(
    State(system): State<Arc<System>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    let mut c = system
        .database
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    manage::info(&mut c, &id)
        .await
        .map(Json)
        .map_err(|_| StatusCode::NOT_FOUND)
}
pub(super) async fn modify(
    State(system): State<Arc<System>>,
    Path(id): Path<String>,
    Json(input): Json<manage::Request>,
) -> Result<StatusCode, (StatusCode, String)> {
    let mut c = system
        .database
        .conn()
        .await
        .map_err(|_| (StatusCode::SERVICE_UNAVAILABLE, "无法连接数据库".into()))?;
    manage::change(&mut c, &id, input)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}
pub(super) async fn cover(
    State(system): State<Arc<System>>,
    Path(id): Path<String>,
) -> Result<Response, StatusCode> {
    let mut c = system
        .database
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

pub(super) async fn collections_list(
    State(system): State<Arc<System>>,
    Path(lib): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    let mut c = system
        .database
        .conn()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    collections::read(&mut c, &lib)
        .await
        .map(Json)
        .map_err(|_| StatusCode::BAD_REQUEST)
}
pub(super) async fn edit_collection(
    State(system): State<Arc<System>>,
    Path(lib): Path<String>,
    Json(input): Json<collections::Request>,
) -> Result<StatusCode, (StatusCode, String)> {
    let mut c = system
        .database
        .conn()
        .await
        .map_err(|_| (StatusCode::SERVICE_UNAVAILABLE, "服务不可用".into()))?;
    collections::change(&mut c, &lib, input)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn prioritize(
    State(s): State<Arc<System>>,
    Path(lib): Path<String>,
    Json(key): Json<String>,
) -> Result<Json<usize>, (StatusCode, String)> {
    crate::library::catalog::prioritize(
        &mut *s.database.conn().await.map_err(bad_request)?,
        &lib,
        &key,
    )
    .await
    .map(Json)
    .map_err(bad_request)
}
