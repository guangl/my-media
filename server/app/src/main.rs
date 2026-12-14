use axum::{Router, extract::Request, http::StatusCode, middleware::Next, routing::get};
use connectrpc::{
    ConnectError, RequestContext, Response, ServiceRequest, ServiceResult, ServiceStream,
};
use diesel_async::{
    AsyncPgConnection, RunQueryDsl,
    pooled_connection::{AsyncDieselConnectionManager, bb8::Pool},
};
use mymedia_core::Budget;
use std::{
    env,
    sync::{Arc, OnceLock},
    time::Duration,
};
use tower_http::services::{ServeDir, ServeFile};
connectrpc::include_generated!();
use mymedia::v1::*;
mod db;
mod jobs;
mod metrics;
struct System {
    pool: OnceLock<db::Db>,
    wake: tokio::sync::Notify,
    setup_lock: tokio::sync::Mutex<()>,
    budget: Budget,
    events: tokio::sync::watch::Sender<Option<Vec<Task>>>,
}
impl System {
    fn new(url: Option<String>) -> Self {
        let pool = OnceLock::new();
        if let Some(url) = url.filter(|s| !s.is_empty()) {
            let _ = pool.set(db::pool(url));
        }
        Self {
            pool,
            budget: Budget::new(2, 1),
            wake: Default::default(),
            setup_lock: Default::default(),
            events: tokio::sync::watch::channel(Some(vec![])).0,
        }
    }
    async fn ready(&self) -> db::Result<&db::Db> {
        let pool = self
            .pool
            .get()
            .ok_or_else(|| db::invalid("尚未配置数据库"))?;
        let mut c = db::connection(pool).await?;
        db::require_current(&mut c).await?;
        Ok(pool)
    }
    async fn conn(&self) -> db::Result<db::Conn> {
        let pool = self
            .pool
            .get()
            .ok_or_else(|| db::invalid("请先配置数据库"))?;
        let mut c = db::connection(pool).await?;
        db::require_current(&mut c).await?;
        Ok(c)
    }
    async fn probe(&self) -> (&'static str, Option<db::Settings>) {
        let Some(pool) = self.pool.get() else {
            return ("unconfigured", None);
        };
        let Some(_permit) = self.budget.try_acquire(false) else {
            return ("busy", None);
        };
        let probe = async {
            let mut c = db::connection(pool).await?;
            match db::inspect(&mut c).await? {
                db::CURRENT => Ok::<_, ConnectError>(Some(db::settings(&mut c).await?)),
                _ => Ok(None),
            }
        };
        match tokio::time::timeout(Duration::from_secs(3), probe).await {
            Ok(Ok(v)) => ("connected", v),
            Ok(Err(e)) if e.code == connectrpc::ErrorCode::FailedPrecondition => {
                ("incompatible", None)
            }
            _ => ("unavailable", None),
        }
    }
    #[cfg(test)]
    async fn database_status(&self) -> &'static str {
        self.probe().await.0
    }
}
#[allow(refining_impl_trait)]
impl SystemService for System {
    async fn get_status(
        &self,
        _: RequestContext,
        _: ServiceRequest<'_, GetStatusRequest>,
    ) -> ServiceResult<GetStatusResponse> {
        let (database, settings) = self.probe().await;
        let (fg, bg) = self.budget.available();
        Response::ok(GetStatusResponse {
            version: env!("CARGO_PKG_VERSION").into(),
            database: database.into(),
            foreground_slots: fg as u32,
            background_slots: bg as u32,
            initialized: settings.is_some(),
            managed_connection: self.pool.get().is_some(),
            server_name: settings
                .as_ref()
                .map(|s| s.server_name.clone())
                .unwrap_or_default(),
            cache_gib: settings.map(|s| s.cache_gib as u32).unwrap_or_default(),
            media_root: db::media().display().to_string(),
            hardware: format!(
                "{} · {} CPUs",
                env::consts::ARCH,
                std::thread::available_parallelism().map_or(1, usize::from)
            ),
            ..Default::default()
        })
    }
    async fn configure(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, ConfigureRequest>,
    ) -> ServiceResult<ConfigureResponse> {
        let applied = r.apply;
        self.setup(r.to_owned_message()).await?;
        Response::ok(ConfigureResponse {
            applied,
            ..Default::default()
        })
    }
    async fn create_library(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, CreateLibraryRequest>,
    ) -> ServiceResult<CreateLibraryResponse> {
        let id = jobs::create(self.ready().await?, r.to_owned_message()).await?;
        self.wake.notify_one();
        Response::ok(CreateLibraryResponse {
            id,
            ..Default::default()
        })
    }
    async fn list_libraries(
        &self,
        _: RequestContext,
        _: ServiceRequest<'_, ListLibrariesRequest>,
    ) -> ServiceResult<ListLibrariesResponse> {
        Response::ok(ListLibrariesResponse {
            libraries: jobs::libraries(self.conn().await?).await?,
            ..Default::default()
        })
    }
    async fn manage_task(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, ManageTaskRequest>,
    ) -> ServiceResult<ManageTaskResponse> {
        let id = jobs::manage(self.conn().await?, r.to_owned_message()).await?;
        self.wake.notify_one();
        Response::ok(ManageTaskResponse {
            id,
            ..Default::default()
        })
    }
    async fn list_tasks(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, ListTasksRequest>,
    ) -> ServiceResult<ListTasksResponse> {
        Response::ok(ListTasksResponse {
            tasks: jobs::list(self.conn().await?, r.id).await?,
            ..Default::default()
        })
    }
    async fn watch_tasks(
        &self,
        _: RequestContext,
        _: ServiceRequest<'_, WatchTasksRequest>,
    ) -> ServiceResult<ServiceStream<WatchTasksResponse>> {
        let initial = jobs::list(self.conn().await?, "").await?;
        Response::ok(self.subscribe(initial))
    }
}
async fn protect(req: Request, next: Next) -> axum::response::Response {
    use axum::response::IntoResponse;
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
#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt().init();
    for dir in ["cache", "metadata", "images"] {
        tokio::fs::create_dir_all(db::data().join(dir)).await?;
    }
    let url = match env::var("MYMEDIA_DATABASE_URL")
        .ok()
        .filter(|s| !s.is_empty())
    {
        Some(url) => Some(url),
        None => match tokio::fs::read_to_string(db::data().join("database.conf")).await {
            Ok(url) => Some(url),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        },
    };
    let system = Arc::new(System::new(url));
    let policy = jobs::RetryPolicy::load()?;
    tokio::spawn(system.clone().worker(policy));
    tokio::spawn(system.clone().broadcast());
    let events = system.events.clone();
    let rpc = connectrpc::Router::new()
        .add_service(system)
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
        .route("/metrics", get(metrics::render))
        .route("/healthz", get(|| async { "ok" }))
        .route_service("/mymedia.v1.SystemService/{method}", rpc)
        .route_service("/tasks", page.clone())
        .route_service("/setup", page)
        .fallback_service(ServeDir::new(root))
        .layer(axum::middleware::from_fn(protect));
    let address = env::var("MYMEDIA_BIND").unwrap_or_else(|_| "127.0.0.1:8787".into());
    let listener = tokio::net::TcpListener::bind(address).await?;
    tracing::info!(address=%listener.local_addr()?,"MyMedia ready");
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let mut term =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .expect("SIGTERM");
            tokio::select! {
                _=tokio::signal::ctrl_c()=>{},
                _=term.recv()=>{}
            }
            events.send_replace(None);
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
