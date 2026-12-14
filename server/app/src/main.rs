use axum::{Router, routing::get};
use connectrpc::{RequestContext, Response, ServiceRequest, ServiceResult};
use diesel_async::{
    AsyncPgConnection, RunQueryDsl,
    pooled_connection::{AsyncDieselConnectionManager, bb8::Pool},
};
use mymedia_core::Budget;
use std::{env, sync::Arc, time::Duration};
use tower_http::services::ServeDir;
connectrpc::include_generated!();
use mymedia::v1::{GetStatusRequest, GetStatusResponse, SystemService};

struct System {
    pool: Option<Pool<AsyncPgConnection>>,
    budget: Budget,
}
impl System {
    fn new(url: Option<String>) -> Self {
        let pool = url.filter(|u| !u.trim().is_empty()).map(|s| {
            Pool::builder()
                .max_size(4)
                .connection_timeout(Duration::from_secs(2))
                .build_unchecked(AsyncDieselConnectionManager::<AsyncPgConnection>::new(s))
        });
        Self {
            pool,
            budget: Budget::new(2, 1),
        }
    }

    async fn database_status(&self) -> &'static str {
        let Some(pool) = &self.pool else {
            return "unconfigured";
        };
        let Some(_permit) = self.budget.try_acquire(false) else {
            return "busy";
        };
        let probe = async {
            let mut conn = pool.get().await.ok()?;
            diesel::sql_query("SELECT 1").execute(&mut conn).await.ok()
        };
        match tokio::time::timeout(Duration::from_secs(3), probe).await {
            Ok(Some(_)) => "connected",
            _ => "unavailable",
        }
    }
}
impl SystemService for System {
    #[allow(refining_impl_trait)]
    async fn get_status(
        &self,
        _: RequestContext,
        _: ServiceRequest<'_, GetStatusRequest>,
    ) -> ServiceResult<GetStatusResponse> {
        let database = self.database_status().await.into();
        let (fg, bg) = self.budget.available();
        Response::ok(GetStatusResponse {
            version: env!("CARGO_PKG_VERSION").into(),
            database,
            foreground_slots: fg as u32,
            background_slots: bg as u32,
            ..Default::default()
        })
    }
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt().init();
    let system = System::new(env::var("MYMEDIA_DATABASE_URL").ok());
    let rpc = connectrpc::Router::new()
        .add_service(Arc::new(system))
        .into_axum_service();
    let root = env::var("MYMEDIA_WEB_DIR").unwrap_or_else(|_| "web/dist".into());
    let app = Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route_service("/mymedia.v1.SystemService/{method}", rpc)
        .fallback_service(ServeDir::new(root));
    let address = env::var("MYMEDIA_BIND").unwrap_or_else(|_| "127.0.0.1:8787".into());
    let listener = tokio::net::TcpListener::bind(address).await?;
    tracing::info!(address=%listener.local_addr()?,"MyMedia ready");
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn setup_does_not_require_database() {
        assert_eq!(System::new(None).database_status().await, "unconfigured");
    }
    #[tokio::test]
    async fn connection_failure_is_bounded() {
        assert_eq!(
            System::new(Some("invalid-url".into()))
                .database_status()
                .await,
            "unavailable"
        );
    }
}
