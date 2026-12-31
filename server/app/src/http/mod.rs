use crate::{
    infrastructure::db, infrastructure::telemetry, monitoring::metrics, playback, system::System,
};
use axum::body::Body;
use axum::response::IntoResponse;
use axum::{
    Router,
    extract::Request,
    http::StatusCode,
    middleware::Next,
    routing::{get, post},
};
use std::env;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;
use tokio_stream::StreamExt;
use tower_http::services::{ServeDir, ServeFile};

mod characters;
mod files;
mod harvest;
mod local_media;
mod maintenance;
mod manage;
mod people;
mod subscriptions;
mod subtitles;
mod watch_order;

async fn protect(req: Request, next: Next) -> axum::response::Response {
    let h = req.headers();
    let bad_origin = h.get("origin").is_some_and(|v| {
        let host = h
            .get("host")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        v != format!("http://{host}").as_str() && v != format!("https://{host}").as_str()
    });
    if bad_origin || h.get("sec-fetch-site").is_some_and(|v| v == "cross-site") {
        return StatusCode::FORBIDDEN.into_response();
    }
    let rpc = req.uri().path().starts_with("/mymedia.v1.SystemService/");
    let path = req.uri().path();
    let stream = req.method() == "GET"
        && (path.starts_with("/play/")
            || path.starts_with("/api/local-media/") && path.ends_with("/audio"));
    let start = Instant::now();
    let response = next.run(req).await;
    if rpc {
        telemetry::RPC_US.fetch_add(start.elapsed().as_micros() as u64, Relaxed);
        telemetry::RPC.fetch_add(1, Relaxed);
    }
    if stream && response.status().is_success() {
        return response.map(|body| {
            Body::from_stream(body.into_data_stream().map(|chunk| {
                if let Ok(bytes) = &chunk {
                    telemetry::MEDIA_BYTES.fetch_add(bytes.len() as u64, Relaxed);
                }
                chunk
            }))
        });
    }
    response
}

pub async fn router(system: Arc<System>) -> std::io::Result<Router> {
    let rpc = connectrpc::Router::new()
        .add_service(system.clone())
        .into_axum_service();
    let root = env::var("MYMEDIA_WEB_DIR").unwrap_or_else(|_| "web/dist".into());
    if let Ok(public) = tokio::fs::canonicalize(&root).await
        && tokio::fs::canonicalize(db::data())
            .await?
            .starts_with(public)
    {
        return Err(std::io::Error::other("应用数据目录不能位于 Web 静态目录内"));
    }
    let page = ServeFile::new(format!("{root}/index.html"));
    let app = Router::new()
        .merge(characters::routes(system.database.clone()))
        .merge(files::routes(system.database.clone()))
        .merge(harvest::routes(system.database.clone()))
        .merge(local_media::routes(system.database.clone()))
        .merge(people::routes(system.database.clone()))
        .merge(subscriptions::routes(system.database.clone()))
        .merge(subtitles::routes(system.database.clone()))
        .merge(watch_order::routes(system.database.clone()))
        .merge(manage::routes(system))
        .nest_service(
            "/images/catalog",
            ServeDir::new(db::data().join("shared/images/catalog")),
        )
        .route(
            "/images/tmdb/{size}/{name}",
            get(crate::metadata::artwork::serve),
        )
        .route("/images/posters/{name}", get(crate::library::poster::serve))
        .route("/play/{token}/menu/{action}", post(playback::menu::command))
        .route("/play/{token}/{resource}", get(playback::deliver))
        .route("/metrics", get(metrics::render))
        .route("/healthz", get(|| async { "ok" }))
        .route_service("/mymedia.v1.SystemService/{method}", rpc)
        .route_service("/subscriptions", page.clone())
        .route_service("/catalog", page.clone())
        .route_service("/viewing", page.clone())
        .route_service("/options", page.clone())
        .route_service("/tasks", page.clone())
        .route_service("/settings", page.clone())
        .route_service("/setup", page)
        .fallback_service(ServeDir::new(root))
        .layer(axum::middleware::from_fn(protect));
    Ok(app)
}
