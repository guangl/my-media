use crate::mymedia::v1::{
    CandidatesRequest, CandidatesResponse, CatalogRequest, CatalogResponse, ChangeItemsRequest,
    ChangeItemsResponse, CheckPathsRequest, CheckPathsResponse, ConfigureRequest,
    ConfigureResponse, CreateLibraryRequest, CreateLibraryResponse, GetStatusRequest,
    GetStatusResponse, LibraryChangesRequest, LibraryChangesResponse, ListLibrariesRequest,
    ListLibrariesResponse, ListTasksRequest, ListTasksResponse, ManageTaskRequest,
    ManageTaskResponse, PlaybackRequest, PlaybackResponse, ScanRulesRequest, ScanRulesResponse,
    ServicesRequest, ServicesResponse, ShelfRequest, ShelfResponse, SystemService,
    UpdateLibraryRequest, UpdateLibraryResponse, UpdateSettingsRequest, UpdateSettingsResponse,
    WatchStateRequest, WatchStateResponse, WatchTasksRequest, WatchTasksResponse,
};
use crate::{
    infrastructure::cache, infrastructure::db, infrastructure::services, ingestion::scanner,
    library, library::catalog, library::search, metadata, monitoring::metrics, playback,
    system::System, tasks::jobs, tasks::schedule, user::shelf, user::viewing,
};
use connectrpc::{
    ConnectError, RequestContext, Response, ServiceRequest, ServiceResult, ServiceStream,
};
use std::env;

#[allow(refining_impl_trait)]
impl SystemService for System {
    async fn library_changes(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, LibraryChangesRequest>,
    ) -> ServiceResult<LibraryChangesResponse> {
        Response::ok(
            catalog::changes::read(
                self.database.ready().await?,
                &self.search,
                &r.to_owned_message().cursor,
            )
            .await?,
        )
    }

    async fn shelf(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, ShelfRequest>,
    ) -> ServiceResult<ShelfResponse> {
        let pool = self.database.ready().await?;
        Response::ok(
            self.reads
                .shelf(pool, r.to_owned_message(), async |request| {
                    shelf::handle(pool, request).await
                })
                .await?,
        )
    }

    async fn playback(
        &self,
        context: RequestContext,
        r: ServiceRequest<'_, PlaybackRequest>,
    ) -> ServiceResult<PlaybackResponse> {
        if context
            .header("x-mymedia-api-major")
            .is_some_and(|v| v != "1")
        {
            return Err(db::invalid("客户端与服务端 API 版本不兼容，当前支持 v1"));
        }
        let client = context
            .header("x-mymedia-version")
            .or_else(|| context.header("user-agent"))
            .and_then(|s| s.to_str().ok())
            .unwrap_or("")
            .chars()
            .take(128)
            .collect();
        let pool = self.database.ready().await?;
        let request = r.to_owned_message();
        let id = request.item_id.clone();
        let av1 = context
            .header("x-mymedia-av1")
            .is_some_and(|v| v == "hardware");
        let result = playback::start(pool, request, client, av1).await;
        if result.is_err() {
            metrics::events::playback_failure(pool, &id).await
        }
        Response::ok(result?)
    }

    async fn watch_state(
        &self,
        context: RequestContext,
        r: ServiceRequest<'_, WatchStateRequest>,
    ) -> ServiceResult<WatchStateResponse> {
        let r = r.to_owned_message();
        if r.action == "fault" {
            if let Some(message) = context
                .header("x-mymedia-playback-fault")
                .and_then(|s| s.to_str().ok())
                .and_then(|code| playback::playback_fault(&r.session, code))
                && let Ok(pool) = self.database.ready().await
            {
                metrics::events::playback_summary(pool, &r.session, message, true).await;
            }
            return Response::ok(WatchStateResponse::default());
        }
        if r.action == "close" {
            if let Some(message) = playback::close(&r.session)
                && let Ok(pool) = self.database.ready().await
            {
                metrics::events::playback_summary(pool, &r.session, message, false).await;
            }
            return Response::ok(WatchStateResponse::default());
        }
        if r.action == "progress" {
            let number =
                |key: &'static str| context.header(key)?.to_str().ok()?.parse::<u32>().ok();
            let state = context
                .header("x-mymedia-playback-state")
                .and_then(|v| v.to_str().ok());
            let reading = playback::live::Reading {
                buffer: number("x-mymedia-buffer-seconds"),
                bitrate: number("x-mymedia-media-bps"),
                drops: number("x-mymedia-dropped-frames"),
                prefetched: number("x-mymedia-prefetched-bytes"),
                waiting: state == Some("waiting"),
                playing: state == Some("playing"),
            };
            let pool = self.database.ready().await?;
            let session = r.session.clone();
            let position = r.position;
            let response = viewing::handle(pool, r).await?;
            if response.affected > 0
                && let Some(message) = playback::touch(&session, position, reading)
            {
                metrics::events::playback_summary(pool, &session, message, true).await;
            }
            return Response::ok(response);
        }
        Response::ok(viewing::handle(self.database.ready().await?, r).await?)
    }

    async fn candidates(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, CandidatesRequest>,
    ) -> ServiceResult<CandidatesResponse> {
        Response::ok(metadata::search(self.database.ready().await?, r.to_owned_message()).await?)
    }

    async fn change_items(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, ChangeItemsRequest>,
    ) -> ServiceResult<ChangeItemsResponse> {
        let changed = catalog::change(self.database.ready().await?, r.to_owned_message()).await?;
        cache::candidates::invalidate();
        Response::ok(changed)
    }

    async fn scan_rules(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, ScanRulesRequest>,
    ) -> ServiceResult<ScanRulesResponse> {
        Response::ok(scanner::rules(self.database.ready().await?, r.to_owned_message()).await?)
    }

    async fn catalog(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, CatalogRequest>,
    ) -> ServiceResult<CatalogResponse> {
        let pool = self.database.ready().await?;
        Response::ok(
            self.reads
                .catalog(
                    pool,
                    &search::POSITION,
                    r.to_owned_message(),
                    async |request| catalog::list(pool, &self.search, request).await,
                )
                .await?,
        )
    }

    async fn update_settings(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, UpdateSettingsRequest>,
    ) -> ServiceResult<UpdateSettingsResponse> {
        cache::save(self.database.conn().await?, r.to_owned_message()).await?;
        self.scans.notify();
        Response::ok(UpdateSettingsResponse::default())
    }

    async fn update_library(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, UpdateLibraryRequest>,
    ) -> ServiceResult<UpdateLibraryResponse> {
        schedule::update(self.database.conn().await?, r.to_owned_message()).await?;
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
        self.database.ready().await?;
        Response::ok(services::handle(r.to_owned_message()).await?)
    }

    async fn check_paths(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, CheckPathsRequest>,
    ) -> ServiceResult<CheckPathsResponse> {
        let results = library::check_paths(r.to_owned_message().roots).await?;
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
        let (database, settings) = self.database.probe(&self.budget).await;
        let (fg, _) = self.budget.available();
        let limit = settings.as_ref().map_or(1, |s| s.scan_limit as usize);
        let bg = self.scans.available(limit);
        let (vips, ffmpeg) = self.diagnostics.status().await;
        let tools = [("libvips", vips), ("FFmpeg", ffmpeg)];
        Response::ok(GetStatusResponse {
            version: env!("CARGO_PKG_VERSION").into(),
            database: database.into(),
            foreground_slots: fg as u32,
            background_slots: bg as u32,
            initialized: settings.is_some(),
            managed_connection: self.database.configured().is_some(),
            server_name: settings
                .as_ref()
                .map(|s| db::display_server_name(&s.server_name).to_owned())
                .unwrap_or_default(),
            scan_limit: limit as u32,
            playback_cache_mode: settings
                .as_ref()
                .map(|s| s.playback_cache_mode.clone())
                .unwrap_or_default(),
            completion_mode: settings
                .as_ref()
                .map(|s| s.completion_mode.clone())
                .unwrap_or_default(),
            subtitle_mode: settings
                .as_ref()
                .map(|s| s.subtitle_mode.clone())
                .unwrap_or_default(),
            playback_cache_mib: settings.as_ref().map_or(0, |s| s.playback_cache_mib as u32),
            // Keep the legacy display string for existing clients.
            diagnostics: tools
                .map(|(name, ok)| format!("{name} {}", if ok { "可用" } else { "未检测到" }))
                .join(" · "),
            missing_tools: tools
                .into_iter()
                .filter(|(_, ok)| !ok)
                .map(|(name, _)| name.to_owned())
                .collect(),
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
        self.database
            .setup(&self.budget, r.to_owned_message())
            .await?;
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
        let id = library::create(self.database.ready().await?, r.to_owned_message()).await?;
        self.scans.notify();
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
            libraries: library::list(self.database.conn().await?).await?,
            ..Default::default()
        })
    }

    async fn manage_task(
        &self,
        _: RequestContext,
        r: ServiceRequest<'_, ManageTaskRequest>,
    ) -> ServiceResult<ManageTaskResponse> {
        let id = jobs::manage(self.database.conn().await?, r.to_owned_message()).await?;
        self.scans.notify();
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
            tasks: jobs::list(self.database.conn().await?, r.id).await?,
            ..Default::default()
        })
    }

    async fn watch_tasks(
        &self,
        _: RequestContext,
        _: ServiceRequest<'_, WatchTasksRequest>,
    ) -> ServiceResult<ServiceStream<WatchTasksResponse>> {
        let initial = jobs::list(self.database.conn().await?, "").await?;
        Response::ok(self.tasks.subscribe(initial))
    }
}
