//! Main-process subscription owner. The lock, scheduler and download requests
//! share one lifetime. Only the main process can open a subscription state file.
use crate::{
    infrastructure::db::{self, Database, Db},
    media,
};
use diesel::{
    QueryableByName, sql_query,
    sql_types::{Bool, Text},
};
use diesel_async::RunQueryDsl;
use mymedia_acquisition::Acquisition;
use serde_json::Value;
use std::{
    env, io,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    thread::{self, JoinHandle},
    time::Duration,
};
use tokio::{runtime::Handle, time::timeout};

static LOCAL: OnceLock<Arc<Acquisition>> = OnceLock::new();

pub(crate) fn local() -> Option<&'static Arc<Acquisition>> {
    LOCAL.get()
}

fn cycle(
    service: &Acquisition,
    database: &Database,
    runtime: &Handle,
    prepare: &impl AsyncFn(&Db, &Value) -> Option<Value>,
) -> Result<(), &'static str> {
    let Some(round) = service.poll()? else {
        return Ok(());
    };
    for path in &round.published {
        if let Some(changes) = database.wake.file_changes.get()
            && changes.try_send(path.clone()).is_err()
        {
            tracing::warn!("文件变更队列已满，等待目录复扫");
        }
    }
    if let Err(reason) = service.recover(&round) {
        tracing::warn!(reason, "换源暂未完成");
    }
    service.discover_due(|offer| {
        let fields = database
            .configured()
            .and_then(|pool| runtime.block_on(prepare(pool, offer.work())));
        service.submit(&round, offer, fields)
    })
}

#[derive(QueryableByName)]
struct Candidate {
    #[diesel(sql_type=Text)]
    path: String,
    #[diesel(sql_type=Text)]
    fingerprint: String,
    #[diesel(sql_type=Bool)]
    mounted: bool,
}

fn prefix(receipt: &Value) -> Option<String> {
    let device = receipt["device"].as_u64()?;
    let parts = &receipt["identity"];
    let inode = parts[0].as_u64()?;
    let bytes = parts[1].as_u64()?;
    let modified = parts[2].as_i64()?;
    Some(format!(
        "{device}:{inode}:{bytes}:{}:{}:",
        modified.div_euclid(1_000_000_000),
        modified.rem_euclid(1_000_000_000)
    ))
}

// A rename can also change ctime. Match the stable portion of the receipt
// through mtime, then verify the entire current catalogue version on disk.
async fn relocated(pool: &Db, prefix: &str) -> Result<bool, &'static str> {
    let wait = "暂时无法核实原文件位置";
    let mut conn = db::connection(pool).await.map_err(|_| wait)?;
    let paths = sql_query(
        "SELECT c.path,c.fingerprint,
        c.root=ANY(l.roots) AND NOT c.root=ANY(l.unavailable) AS mounted
        FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
        WHERE NOT c.removed AND NOT l.retired
          AND split_part(c.fingerprint,':',1)=split_part($1,':',1)
          AND split_part(c.fingerprint,':',2)=split_part($1,':',2)
          AND starts_with(c.fingerprint,$1) LIMIT 2",
    )
    .bind::<Text, _>(prefix)
    .load::<Candidate>(&mut conn)
    .await
    .map_err(|_| wait)?;
    drop(conn);
    match paths.as_slice() {
        [] => Ok(false),
        [item] if item.mounted => match Path::new(&item.path).try_exists() {
            Ok(false) => Ok(false),
            Ok(true) if media::same(&item.path, &item.fingerprint) => Ok(true),
            _ => Err(wait),
        },
        _ => Err(wait),
    }
}

fn location(path: Option<PathBuf>, remote: bool, configured: bool) -> io::Result<Option<PathBuf>> {
    if remote {
        return Err(io::Error::other(
            "已停用远程订阅调度。请先停止旧实例，备份状态目录，将 MYMEDIA_SUBSCRIPTIONS_STATE 指向原状态文件并移除 MYMEDIA_SUBSCRIPTIONS_URL",
        ));
    }
    match path {
        Some(path) if !path.is_absolute() => Err(io::Error::other("订阅状态文件需要绝对路径")),
        Some(path) => Ok(Some(path)),
        None if configured => Ok(Some(db::data().join("subscriptions/state.json"))),
        _ => Ok(None),
    }
}

pub(crate) fn start(
    database: Arc<Database>,
    runtime: Handle,
    prepare: impl AsyncFn(&Db, &Value) -> Option<Value> + Send + 'static,
) -> io::Result<Option<JoinHandle<()>>> {
    let Some(path) = location(
        env::var_os("MYMEDIA_SUBSCRIPTIONS_STATE")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from),
        env::var("MYMEDIA_SUBSCRIPTIONS_URL").is_ok_and(|s| !s.trim().is_empty()),
        env::var("QB_URL").is_ok_and(|s| !s.is_empty())
            || env::var("XUNLEI_PRIMARY").as_deref() == Ok("1"),
    )?
    else {
        return Ok(None);
    };
    let catalogue = database.clone();
    let background = runtime.clone();
    let (service, wake) = Acquisition::hosted(path, move |receipt| {
        let Some(stamp) = prefix(receipt) else {
            return Ok(false);
        };
        let pool = catalogue.configured().ok_or("等待媒体库连接")?;
        background.block_on(async {
            timeout(Duration::from_secs(3), relocated(pool, &stamp))
                .await
                .map_err(|_| "核对文件位置超时")?
        })
    })
    .map_err(io::Error::other)?;
    LOCAL
        .set(service.clone())
        .map_err(|_| io::Error::other("订阅调度已启动"))?;
    if env::var("QB_URL").is_ok_and(|url| !url.trim().is_empty()) {
        runtime.spawn(monitor_downloader(service.clone()));
    }
    thread::Builder::new()
        .name("media-acquisition".into())
        .spawn(move || {
            while !service.stopping() {
                if let Err(reason) = cycle(&service, &database, &runtime, &prepare) {
                    tracing::warn!(reason, "订阅调度暂未完成");
                }
                if !service.stopping() {
                    let _ = wake.recv_timeout(Duration::from_secs(10));
                }
            }
        })
        .map(Some)
}

async fn monitor_downloader(service: Arc<Acquisition>) {
    while !service.stopping() {
        let owner = service.clone();
        if tokio::task::spawn_blocking(move || owner.refresh_downloader())
            .await
            .is_err()
        {
            tracing::warn!("下载器状态刷新失败");
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
}

#[cfg(test)]
#[path = "../../../../tests/app/subscriptions/host/tests.rs"]
mod tests;
