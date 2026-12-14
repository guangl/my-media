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
mod cache;
mod catalog;
mod db;
mod jobs;
mod metadata;
mod metrics;
mod playback;
mod scanner;
mod schedule;
mod services;
mod viewing;
struct System {
    pool: OnceLock<db::Db>,
    wake: tokio::sync::Notify,
    setup_lock: tokio::sync::Mutex<()>,
    budget: Budget,
    scans: Arc<tokio::sync::Semaphore>,
    diagnostics: tokio::sync::OnceCell<String>,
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
            scans: Arc::new(tokio::sync::Semaphore::new(4)),
            diagnostics: Default::default(),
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
    async fn playback(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, PlaybackRequest>,
    ) -> ServiceResult<PlaybackResponse> {
        Response::ok(playback::start(self.ready().await?, r.to_owned_message()).await?)
    }
    async fn watch_state(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, WatchStateRequest>,
    ) -> ServiceResult<WatchStateResponse> {
        let r = r.to_owned_message();
        if r.action == "close" {
            playback::close(&r.session);
            return Response::ok(WatchStateResponse::default());
        }
        if r.action == "progress" {
            playback::touch(&r.session);
        }
        Response::ok(viewing::handle(self.ready().await?, r).await?)
    }
    async fn candidates(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, CandidatesRequest>,
    ) -> ServiceResult<CandidatesResponse> {
        Response::ok(metadata::search(self.ready().await?, r.to_owned_message()).await?)
    }

    async fn change_items(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, ChangeItemsRequest>,
    ) -> ServiceResult<ChangeItemsResponse> {
        Response::ok(catalog::change(self.ready().await?, r.to_owned_message()).await?)
    }

    async fn scan_rules(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, ScanRulesRequest>,
    ) -> ServiceResult<ScanRulesResponse> {
        Response::ok(scanner::rules(self.ready().await?, r.to_owned_message()).await?)
    }

    async fn catalog(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, CatalogRequest>,
    ) -> ServiceResult<CatalogResponse> {
        Response::ok(catalog::list(self.ready().await?, r.to_owned_message()).await?)
    }

    async fn update_settings(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, UpdateSettingsRequest>,
    ) -> ServiceResult<UpdateSettingsResponse> {
        cache::save(self.conn().await?, r.to_owned_message()).await?;
        self.wake.notify_one();
        Response::ok(UpdateSettingsResponse::default())
    }
    async fn update_library(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, UpdateLibraryRequest>,
    ) -> ServiceResult<UpdateLibraryResponse> {
        schedule::update(self.conn().await?, r.to_owned_message()).await?;
        Response::ok(UpdateLibraryResponse::default())
    }
    async fn services(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, ServicesRequest>,
    ) -> ServiceResult<ServicesResponse> {
        let _permit = self
            .budget
            .try_acquire(false)
            .ok_or_else(|| ConnectError::resource_exhausted("服务繁忙"))?;
        Response::ok(services::handle(self.ready().await?, r.to_owned_message()).await?)
    }
    async fn check_paths(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, CheckPathsRequest>,
    ) -> ServiceResult<CheckPathsResponse> {
        let roots = r.to_owned_message().roots;
        let results = tokio::task::spawn_blocking(move || {
            jobs::validate(roots).map(|paths| {
                paths
                    .into_iter()
                    .map(|path| {
                        let writable = std::ffi::CString::new(path.as_bytes()).is_ok_and(|p| {
                            // SAFETY: p lives through access and is NUL terminated.
                            unsafe { libc::access(p.as_ptr(), libc::W_OK) == 0 }
                        });
                        format!(
                            "{path} · 可读 · {}",
                            if writable {
                                "具备写权限"
                            } else {
                                "只读"
                            }
                        )
                    })
                    .collect()
            })
        })
        .await
        .map_err(db::offline)??;
        Response::ok(CheckPathsResponse {
            results,
            ..Default::default()
        })
    }
    async fn get_status(
        &self,
        _: RequestContext,
        _: ServiceRequest<'_, GetStatusRequest>,
    ) -> ServiceResult<GetStatusResponse> {
        let (database, settings) = self.probe().await;
        let (fg, _) = self.budget.available();
        let limit = settings.as_ref().map_or(1, |s| s.scan_limit as usize);
        let bg = limit.saturating_sub(4 - self.scans.available_permits());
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
            scan_limit: limit as u32,
            diagnostics: self
                .diagnostics
                .get_or_init(metrics::diagnostics)
                .await
                .clone(),
            cache_dir: cache::path().display().to_string(),
            cache_mib: std::sync::atomic::AtomicU64::load(
                &cache::SIZE,
                std::sync::atomic::Ordering::Relaxed,
            ) as f64
                / 1048576.0,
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
    if env::args().nth(1).as_deref() == Some("--check-images") {
        return metrics::check_images().await;
    }
    for dir in ["cache", "metadata", "images/catalog"] {
        tokio::fs::create_dir_all(db::data().join(dir)).await?;
    }
    if let Ok(media) = db::media().canonicalize() {
        let mut candidate = cache::path();
        while !candidate.exists() && candidate.pop() {}
        if candidate.canonicalize().is_ok_and(|p| p.starts_with(media)) {
            return Err(std::io::Error::other("缓存目录不能位于媒体目录内"));
        }
    }
    tokio::fs::create_dir_all(cache::path()).await?;
    let cache_path = cache::path().canonicalize()?;
    if let Ok(media) = db::media().canonicalize()
        && (cache_path.starts_with(&media) || media.starts_with(&cache_path))
    {
        return Err(std::io::Error::other("缓存与媒体目录不能重叠"));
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
    tokio::spawn(schedule::monitor(system.clone()));
    tokio::spawn(scanner::monitor(system.clone()));
    tokio::spawn(metadata::worker(system.clone()));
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
        .nest_service(
            "/images/catalog",
            ServeDir::new(db::data().join("images/catalog")),
        )
        .route("/play/{token}/{resource}", get(playback::deliver))
        .route("/metrics", get(metrics::render))
        .route("/healthz", get(|| async { "ok" }))
        .route_service("/mymedia.v1.SystemService/{method}", rpc)
        .route_service("/catalog", page.clone())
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
