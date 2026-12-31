#![recursion_limit = "256"]

use axum::serve::ListenerExt;
use infrastructure::cache;
use infrastructure::db;
use infrastructure::resources;
use infrastructure::telemetry;
use ingestion::files;
use ingestion::scanner;
use library::storage;
use monitoring::notifications;
use monitoring::updates;
use std::env;
use std::sync::Arc;
use std::time::Duration;
use system::System;
use tasks::background;
use tasks::jobs;
use tasks::schedule;
use tasks::subscription_prefetch;
use tokio::runtime::{Builder, Handle};
use tracing_subscriber::{filter::Targets, layer::SubscriberExt, util::SubscriberInitExt};

mod http;
mod infrastructure;
mod ingestion;
mod library;
mod media;
mod metadata;
mod monitoring;
mod novels;
mod playback;
mod rpc;
mod subscriptions;
mod subtitles;
mod system;
mod tasks;
mod user;

connectrpc::include_generated!();

fn main() -> std::io::Result<()> {
    // Do not silently drop download protection after upgrading an old deployment.
    for legacy in ["MYMEDIA_QBITTORRENT_URL", "QB_URL", "XUNLEI_API_KEY"] {
        if env::var(legacy).is_ok_and(|v| !v.trim().is_empty()) {
            return Err(std::io::Error::other(format!(
                "请将 {legacy} 迁移至集成服务，按 docs/服务间通信.md 启用下载保护或下载器"
            )));
        }
    }

    resources::observe_playback(resources::PlaybackUsage {
        active: playback::active,
        in_use: playback::live::in_use,
    });
    // Keep file scans and tool launches off the HTTP reactor. Both runtimes
    // stay alive until requests and the metadata shutdown barrier finish.
    let workers = Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("media-jobs")
        .enable_all()
        .build()?;
    let http = Builder::new_multi_thread()
        .event_interval(8)
        .enable_all()
        .build()?;
    http.block_on(run(workers.handle()))
}

async fn run(workers: &Handle) -> std::io::Result<()> {
    tracing_subscriber::registry()
        .with(
            Targets::new()
                .with_default(tracing::Level::INFO)
                .with_target("tantivy", tracing::Level::WARN),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();
    let command = env::args().nth(1);
    match command.as_deref() {
        Some("--check-images") => return resources::check_images().await,
        Some("--translation-server") => {
            return Err(std::io::Error::other(
                "翻译服务已独立，请启动 mymedia-translation",
            ));
        }
        _ => {}
    }
    std::sync::LazyLock::force(&telemetry::STARTED);
    prepare_storage().await?;
    let url = database_url().await?;
    if command.as_deref() == Some("--import-subscriptions") {
        let database = db::Database::new(url);
        return tokio::task::spawn_blocking(move || subscriptions::host::import(database))
            .await
            .map_err(std::io::Error::other)?;
    }
    if command.as_deref() == Some("--cutover") {
        let database = db::Database::new(url);
        return tokio::task::spawn_blocking(move || {
            subscriptions::host::cutover::execute(database)
        })
        .await
        .map_err(std::io::Error::other)?;
    }
    if command.as_deref() == Some("--sync-layout") {
        let pool = db::pool(url.ok_or_else(|| std::io::Error::other("未配置数据库"))?);
        return storage::sync(&pool)
            .await
            .map_err(|_| std::io::Error::other("资料目录同步失败"));
    }
    let system = Arc::new(System::new(url));
    let policy = jobs::RetryPolicy::load()?;
    if system.database.configured().is_some() {
        let startup = system.clone();
        workers.spawn(async move {
            // Keep the status UI available while a configured database is offline.
            loop {
                let (state, _) = startup.database.probe(&startup.budget).await;
                if state == "connected" {
                    break;
                }
                tokio::time::sleep(Duration::from_secs(15)).await;
            }
        });
    }
    let database = &system.database;
    workers.spawn(updates::monitor());
    if infrastructure::services::metadata_configured() {
        workers.spawn(metadata::mapping_sync::monitor(database.clone()));
        workers.spawn(metadata::mapping_sync::archive::monitor(database.clone()));
        workers.spawn(metadata::mapping_sync::imdb(database.clone()));
        workers.spawn(metadata::actresses::monitor(database.clone()));
        workers.spawn(metadata::artwork::portraits(database.clone()));
        workers.spawn(metadata::artwork::monitor(database.clone()));
    }
    workers.spawn(user::shelf::warm(database.clone(), system.reads.clone()));
    workers.spawn(playback::warm_tracks(database.clone()));
    workers.spawn(storage::monitor(database.clone()));
    workers.spawn(db::listen(database.clone()));
    workers.spawn(notifications::monitor(database.clone()));
    workers.spawn(novels::monitor(database.clone()));
    // Load durable subscription receipts before scans or pending intake can move files.
    let acquisition = subscriptions::host::start(
        database.clone(),
        workers.clone(),
        subscription_prefetch::for_download,
    )
    .await?;
    workers.spawn(files::auto::monitor(database.clone()));
    workers.spawn(system.scans.clone().worker(database.clone(), policy));
    workers.spawn(system.tasks.clone().broadcast(database.clone()));
    workers.spawn(files::duplicates::worker(database.clone()));
    workers.spawn(background::worker(database.clone()));
    workers.spawn(subscription_prefetch::worker(database.clone()));
    workers.spawn(subscriptions::quality::worker(database.clone()));
    workers.spawn(subtitles::worker(database.clone()));
    workers.spawn(schedule::monitor(database.clone(), system.scans.notifier()));
    workers.spawn(scanner::monitor(database.clone(), system.scans.notifier()));
    let (stop_metadata, shutdown) = tokio::sync::watch::channel(());
    let metadata = workers.spawn(metadata::worker(database.clone(), shutdown));
    workers.spawn(jobs::index::search_worker(
        database.clone(),
        system.search.clone(),
    ));
    let tasks = system.tasks.clone();
    let app = http::router(system).await?;
    let address = env::var("MYMEDIA_BIND").unwrap_or_else(|_| "127.0.0.1:8787".into());
    let listener = tokio::net::TcpListener::bind(address).await?;
    tracing::info!(address=%listener.local_addr()?,"片屿已就绪");
    let listener = listener.tap_io(|socket| {
        if let Err(error) = socket.set_nodelay(true) {
            tracing::debug!(%error, "TCP_NODELAY unavailable");
        }
    });
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let mut term =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .expect("SIGTERM");
            tokio::select! {
                _=tokio::signal::ctrl_c()=>{},
                _=term.recv()=>{}
            }
            subscriptions::host::shutdown();
            drop(stop_metadata);
            tasks.shutdown();
        })
        .await?;
    if let Some(worker) = acquisition {
        tokio::task::spawn_blocking(move || worker.join())
            .await
            .map_err(std::io::Error::other)?
            .map_err(|_| std::io::Error::other("订阅调度线程异常"))?;
    }
    // Let short in-flight refreshes release their database slots on restart.
    // Longer jobs are still fenced by their lease and can be reclaimed.
    if tokio::time::timeout(Duration::from_secs(2), metadata)
        .await
        .is_err()
    {
        tracing::warn!("metadata shutdown timed out, pending lease recovery");
    }
    Ok(())
}

async fn prepare_storage() -> std::io::Result<()> {
    tokio::fs::create_dir_all(db::data()).await?;
    storage::prepare(&db::data())?;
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
    Ok(())
}

async fn database_url() -> std::io::Result<Option<String>> {
    let url = match env::var("MYMEDIA_DATABASE_URL")
        .ok()
        .filter(|s| !s.is_empty())
    {
        Some(url) => Some(url),
        None => match tokio::fs::read_to_string(db::data().join("config/database.conf")).await {
            Ok(url) => Some(url),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        },
    };
    Ok(url)
}
