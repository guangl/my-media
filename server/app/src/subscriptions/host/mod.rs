//! Main-process subscription owner. The lock, scheduler and download requests
//! share one lifetime. PostgreSQL owns the durable revision.
use crate::{
    infrastructure::db::{self, Database, Db},
    media,
};
use diesel::{
    QueryableByName, sql_query,
    sql_types::{Bool, Integer, Text},
};
use diesel_async::RunQueryDsl;
use mymedia_acquisition::{Acquisition, AnimeGuide};
use serde_json::Value;
use std::{
    env, io,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
#[cfg(test)]
pub(crate) use tests::fixture;
use tokio::{runtime::Handle, time::timeout};

pub(crate) mod cutover;
mod store;

static ENABLED: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);

pub(crate) fn pending() -> bool {
    ENABLED.load(Ordering::Acquire) && local().is_none()
}
pub(crate) fn shutdown() {
    STOP.store(true, Ordering::Release);
    if let Some(owner) = LOCAL.get() {
        owner.shutdown();
    }
}

static LOCAL: OnceLock<Arc<Acquisition>> = OnceLock::new();

pub(crate) fn local() -> Option<&'static Arc<Acquisition>> {
    LOCAL.get().filter(|owner| !owner.stopping())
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
    service.discover_with_guide(
        |show| {
            let pool = database.configured().ok_or("媒体库未连接")?;
            runtime.block_on(anime_guide(pool, show))
        },
        |offer| {
            let fields = database
                .configured()
                .and_then(|pool| runtime.block_on(prepare(pool, offer.work())));
            service.submit(&round, offer, fields)
        },
    )
}

#[derive(QueryableByName)]
struct SeasonRow {
    #[diesel(sql_type=Integer)]
    tmdb_id: i32,
    #[diesel(sql_type=Integer)]
    season: i32,
    #[diesel(sql_type=Integer)]
    first: i32,
    #[diesel(sql_type=Integer)]
    total: i32,
    #[diesel(sql_type=Bool)]
    aired: bool,
    #[diesel(sql_type=Integer)]
    archive_first: i32,
}

fn mapped_season(show: &Value, rows: &[SeasonRow]) -> Result<Option<AnimeGuide>, &'static str> {
    let Some(row) = rows.first() else {
        return Ok(None);
    };
    let hint = subscription_core::tmdb_hint(show["title"].as_str().unwrap_or_default());
    // A special owns just one numbered episode. Never infer season zero
    // from a missing mapping or from a gap in a regular season.
    if row.season == 0 || show["season"] == 0 {
        if rows.len() != 1
            || row.season != 0
            || show["season"] != 0
            || row.tmdb_id <= 0
            || hint != Some(row.tmdb_id.to_string().as_str())
            || row.first < 1
            || row.first != row.total
            || row.archive_first != 1
            || show["start"] != row.first
            || show["end"] != row.first
            || show["total"] != 1
        {
            return Err("番剧特别篇映射不完整或冲突");
        }
    } else if row.tmdb_id <= 0
        || row.season < 0
        || row.first <= 0
        || row.first > row.total
        || rows.iter().any(|other| other.total != row.total)
        || hint.is_some_and(|id| id != row.tmdb_id.to_string() || show["season"] != row.season)
    {
        return Err("番剧季集映射不完整或冲突");
    }
    Ok(Some(AnimeGuide {
        first: row.first.into(),
        total: row.total.into(),
        aired: rows.iter().all(|r| r.aired),
        archive_first: row.archive_first.into(),
    }))
}

async fn anime_guide(pool: &Db, show: &Value) -> Result<Option<AnimeGuide>, &'static str> {
    let id = show["bgm"]
        .as_i64()
        .and_then(|id| i32::try_from(id).ok())
        .ok_or("番剧编号无效")?;
    let error = "番剧季表暂时不可用";
    let read = async {
        let mut conn = db::connection(pool).await.map_err(|_| error)?;
        // Keep ambiguous targets visible as conflicts. A partial episode
        // mapping is not a season length. Check each language independently.
        sql_query(db::projection::render(
            "SELECT CASE WHEN @{target:subject} AND t.kind=@{guide_kind} THEN coalesce(t.tmdb_id,0) ELSE 0 END tmdb_id,
             coalesce(t.season,-1) season, coalesce(t.episode,1) AS first,
             CASE WHEN t.season=0 THEN coalesce(t.episode,0)
                  WHEN min(g.episode)=1 AND count(*)=count(DISTINCT g.episode)
                  AND max(g.episode)=count(*) THEN max(g.episode) ELSE 0 END total,
             CASE WHEN t.season=0 THEN coalesce(b.aired,false)
                  ELSE bool_and(g.air IS NOT NULL AND g.air <= (now() AT TIME ZONE 'Asia/Shanghai')::date) END aired,
             CASE WHEN t.season=0 AND a.expected=1 AND b.listed=1 AND b.first_number=1 THEN 1
                  WHEN a.expected=max(g.episode)-coalesce(t.episode,1)+1
                       AND a.expected=b.listed AND a.expected=b.distinct_numbers
                       AND a.expected=b.last_number-b.first_number+1 AND b.aired
                  THEN b.first_number ELSE 0 END archive_first
             FROM mymedia.subject_target t
             LEFT JOIN mymedia.anime_catalog a ON a.subject=t.bangumi
             LEFT JOIN LATERAL (
                SELECT count(*) listed, count(DISTINCT number) distinct_numbers,
                       min(number) first_number, max(number) last_number,
                       bool_and(air IS NOT NULL AND air <= (now() AT TIME ZONE 'Asia/Shanghai')::date) aired
                FROM mymedia.anime_broadcast WHERE subject=t.bangumi
             ) b ON true
             LEFT JOIN mymedia.guide_episode g
               ON g.provider=@{guide} AND g.mapping=@{default_mapping} AND g.external_id=t.tmdb_id::text
              AND g.season=t.season AND t.season>0 AND g.episode>0
             WHERE t.bangumi=$1 GROUP BY t.bangumi,t.position,g.language,a.expected,
                b.listed,b.distinct_numbers,b.first_number,b.last_number,b.aired"))
            .bind::<Integer,_>(id)
            .load::<SeasonRow>(&mut *conn).await.map_err(|_| error)
    };
    let rows = timeout(Duration::from_secs(3), read)
        .await
        .map_err(|_| error)??;
    mapped_season(show, &rows)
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

/// A maintenance invocation never starts workers or contacts downloaders.
/// The import transaction reads its own rows back before publishing revision 1.
pub(crate) fn import(database: Database) -> io::Result<()> {
    let path = env::var_os("MYMEDIA_SUBSCRIPTIONS_STATE")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_file())
        .ok_or_else(|| {
            io::Error::other("请指定现有状态文件的绝对路径 MYMEDIA_SUBSCRIPTIONS_STATE")
        })?;
    let runtime = Handle::current();
    let (stored, save, _lease) = runtime
        .block_on(store::open(&database, runtime.clone(), true))
        .map_err(io::Error::other)?;
    if stored.is_some() {
        tracing::info!("数据库已有订阅状态，已验证可读，跳过旧文件");
        return Ok(());
    }
    Acquisition::persistent(path, None, save, |_| Ok(false), false).map_err(io::Error::other)?;
    tracing::info!("订阅和下载状态已导入并核对");
    Ok(())
}

pub(crate) async fn start(
    database: Arc<Database>,
    runtime: Handle,
    prepare: impl AsyncFn(&Db, &Value) -> Option<Value> + Send + 'static,
) -> io::Result<Option<JoinHandle<()>>> {
    let Some(path) = location(
        env::var_os("MYMEDIA_SUBSCRIPTIONS_STATE")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from),
        env::var("MYMEDIA_SUBSCRIPTIONS_URL").is_ok_and(|s| !s.trim().is_empty()),
        mymedia_peers::enabled("MYMEDIA_SUBSCRIPTIONS_ENABLED")
            || mymedia_peers::enabled("MYMEDIA_QB_ENABLED")
            || env::var("XUNLEI_PRIMARY").as_deref() == Ok("1"),
    )?
    else {
        return Ok(None);
    };
    ENABLED.store(true, Ordering::Release);
    // An uninitialized database must still expose setup. Until it is ready
    // intake and deletion are fenced, and no subscription can be scheduled.
    let ready = if let Some(pool) = database.configured()
        && let Ok(mut c) = db::connection(pool).await
    {
        db::inspect(&mut c).await.is_ok_and(|v| v > 0)
    } else {
        false
    };
    let initial = if ready {
        let db = database.clone();
        let handle = runtime.clone();
        let path = path.clone();
        Some(
            tokio::task::spawn_blocking(move || activate(db, handle, path))
                .await
                .map_err(io::Error::other)??,
        )
    } else {
        None
    };
    thread::Builder::new()
        .name("media-acquisition".into())
        .spawn(move || {
            let (service, wake, lease) = if let Some(active) = initial {
                active
            } else {
                loop {
                    if STOP.load(Ordering::Acquire) {
                        return;
                    }
                    if runtime.block_on(database.ready()).is_ok() {
                        match activate(database.clone(), runtime.clone(), path.clone()) {
                            Ok(active) => break active,
                            Err(error) => {
                                tracing::error!(%error,"订阅调度未启动");
                                return;
                            }
                        }
                    }
                    thread::sleep(Duration::from_secs(1));
                }
            };
            while !service.stopping() && !STOP.load(Ordering::Acquire) {
                if !store::healthy(&lease, &runtime) {
                    tracing::error!("订阅数据库会话中断，调度已停止，请重启主服务");
                    service.shutdown();
                    break;
                }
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

type Active = (
    Arc<Acquisition>,
    std::sync::mpsc::Receiver<()>,
    store::Lease,
);
fn activate(database: Arc<Database>, runtime: Handle, path: PathBuf) -> io::Result<Active> {
    let (stored, save, lease) = runtime
        .block_on(store::open(&database, runtime.clone(), true))
        .map_err(io::Error::other)?;
    let background = runtime.clone();
    let (service, wake) = Acquisition::persistent(
        path,
        stored,
        save,
        move |receipt| {
            let Some(stamp) = prefix(receipt) else {
                return Ok(false);
            };
            let pool = database.configured().ok_or("等待媒体库连接")?;
            background.block_on(async {
                timeout(Duration::from_secs(3), relocated(pool, &stamp))
                    .await
                    .map_err(|_| "核对文件位置超时")?
            })
        },
        false,
    )
    .map_err(io::Error::other)?;
    LOCAL
        .set(service.clone())
        .map_err(|_| io::Error::other("订阅调度已启动"))?;
    if mymedia_peers::enabled("MYMEDIA_QB_ENABLED") {
        runtime.spawn(monitor_downloader(service.clone()));
    }
    Ok((service, wake, lease))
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
