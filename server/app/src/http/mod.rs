use crate::{System, db, metrics, playback};
use axum::response::IntoResponse;
use axum::{Router, extract::Request, http::StatusCode, middleware::Next, routing::get};
use std::env;
use std::sync::Arc;
use tower_http::services::{ServeDir, ServeFile};

mod files;
mod manage;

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
    next.run(req).await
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
        .merge(files::routes(system.clone()))
        .merge(manage::routes(system))
        .nest_service(
            "/images/catalog",
            ServeDir::new(db::data().join("images/catalog")),
        )
        .route("/images/posters/{name}", get(crate::poster::serve))
        .route("/play/{token}/{resource}", get(playback::deliver))
        .route("/metrics", get(metrics::render))
        .route("/healthz", get(|| async { "ok" }))
        .route_service("/mymedia.v1.SystemService/{method}", rpc)
        .route_service("/catalog", page.clone())
        .route_service("/tasks", page.clone())
        .route_service("/setup", page)
        .fallback_service(ServeDir::new(root))
        .layer(axum::middleware::from_fn(protect));
    Ok(app)
}
