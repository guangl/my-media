use crate::mymedia::v1::ConfigureRequest;
use crate::telemetry;
use connectrpc::ConnectError;
pub(crate) use database::Database;
use diesel::sql_types::{Integer, Text};
use diesel::{QueryableByName, sql_query};
use diesel_async::{AsyncConnection, SimpleAsyncConnection};
use diesel_async::{
    AsyncPgConnection, RunQueryDsl,
    pooled_connection::{AsyncDieselConnectionManager, bb8::Pool},
};
use std::env;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

pub(crate) use wake::listen;

mod database;
pub(crate) mod limits;
#[cfg(test)]
mod tests;
mod wake;

/// A single text column named data. Each query owns decoding its payload.
#[derive(QueryableByName)]
pub(crate) struct TextRow {
    #[diesel(sql_type=Text)]
    pub(crate) data: String,
}

const MIGRATIONS: &[&str] = &[
    include_str!("../../../migrations/0001_initial.sql"),
    include_str!("../../../migrations/0002_favorite_clock.sql"),
    include_str!("../../../migrations/0003_activity_log.sql"),
    include_str!("../../../migrations/0004_review.sql"),
    include_str!("../../../migrations/0005_review_limits.sql"),
    include_str!("../../../migrations/0006_harvest.sql"),
    include_str!("../../../migrations/0007_catalog_read.sql"),
    include_str!("../../../migrations/0008_skip_defaults.sql"),
    include_str!("../../../migrations/0009_caption_review.sql"),
    include_str!("../../../migrations/0010_anime_mapping.sql"),
    include_str!("../../../migrations/0011_maintenance.sql"),
    include_str!("../../../migrations/0012_original_episodes.sql"),
    include_str!("../../../migrations/0013_playback_cache.sql"),
    include_str!("../../../migrations/0014_read_revision.sql"),
    include_str!("../../../migrations/0015_catalog_reads.sql"),
    include_str!("../../../migrations/0016_background.sql"),
    include_str!("../../../migrations/0017_playback_defaults.sql"),
    include_str!("../../../migrations/0018_subtitle_notice.sql"),
    include_str!("../../../migrations/0019_playback_budget.sql"),
    include_str!("../../../migrations/0020_work_memory.sql"),
    include_str!("../../../migrations/0021_annual_episodes.sql"),
    include_str!("../../../migrations/0022_worker_wakeups.sql"),
    include_str!("../../../migrations/0023_caption_fill.sql"),
    include_str!("../../../migrations/0024_subtitle_language.sql"),
    include_str!("../../../migrations/0025_subtitle_timing.sql"),
    include_str!("../../../migrations/0026_subtitle_identity.sql"),
    include_str!("../../../migrations/0027_library_roots.sql"),
];
pub const CURRENT: i32 = MIGRATIONS.len() as i32;
pub type Db = Pool<AsyncPgConnection>;
pub type Conn = diesel_async::pooled_connection::bb8::PooledConnection<'static, AsyncPgConnection>;
pub type Result<T> = std::result::Result<T, ConnectError>;
pub fn offline<T>(_: T) -> ConnectError {
    ConnectError::unavailable("无法访问数据库，请检查地址、端口、数据库名及账号权限")
}

pub fn invalid(msg: &str) -> ConnectError {
    ConnectError::invalid_argument(msg)
}

pub fn data() -> PathBuf {
    env::var_os("MYMEDIA_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| "data".into())
}

pub fn media() -> PathBuf {
    env::var_os("MYMEDIA_MEDIA_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/media".into())
}

pub fn pool(url: String) -> Db {
    Pool::builder()
        .max_size(4)
        .connection_timeout(Duration::from_secs(2))
        .build_unchecked(AsyncDieselConnectionManager::<AsyncPgConnection>::new(url))
}

pub async fn connection(pool: &Db) -> Result<Conn> {
    let start = std::time::Instant::now();
    let result = pool.get_owned().await;
    telemetry::CHECKOUTS.fetch_add(1, Relaxed);
    telemetry::WAIT.fetch_add(start.elapsed().as_micros() as u64, Relaxed);
    let mut conn = result.map_err(|error| {
        telemetry::connection_failure();
        offline(error)
    })?;
    conn.set_instrumentation(telemetry::instrument());
    Ok(conn)
}

#[derive(QueryableByName)]
struct Version {
    #[diesel(sql_type=Integer)]
    version: i32,
}

#[derive(QueryableByName)]
pub struct Settings {
    #[diesel(sql_type=Text)]
    pub server_name: String,
    #[diesel(sql_type=Integer)]
    pub cache_gib: i32,
    #[diesel(sql_type=Integer)]
    pub scan_limit: i32,
    #[diesel(sql_type=Text)]
    pub playback_cache_mode: String,
    #[diesel(sql_type=Integer)]
    pub playback_cache_mib: i32,
    #[diesel(sql_type=Text)]
    pub completion_mode: String,
    #[diesel(sql_type=Text)]
    pub subtitle_mode: String,
}

pub(super) fn display_server_name(name: &str) -> &str {
    match name {
        "MyMedia" => "片屿",
        custom => custom,
    }
}

pub async fn settings(c: &mut AsyncPgConnection) -> Result<Settings> {
    sql_query("SELECT server_name, cache_gib, scan_limit, playback_cache_mode, playback_cache_mib, completion_mode, subtitle_mode FROM mymedia.settings WHERE singleton")
        .get_result(c)
        .await
        .map_err(offline)
}

async fn stored_version(c: &mut AsyncPgConnection) -> diesel::QueryResult<i32> {
    // Only a missing schema represents an empty database. The early v1
    // prototype had a version row but no initialization log.
    Ok(sql_query(
        "SELECT CASE WHEN version > 0 AND to_regclass('mymedia.upgrade_log') IS NOT NULL
                AND (version < 2 OR to_regclass('mymedia.favorite_clock') IS NOT NULL)
                     THEN version ELSE -1 END AS version
         FROM mymedia.schema_version WHERE singleton",
    )
    .get_result::<Version>(c)
    .await?
    .version)
}

pub async fn require_current(c: &mut AsyncPgConnection) -> Result<()> {
    if stored_version(c).await.map_err(offline)? != CURRENT {
        return Err(ConnectError::failed_precondition("数据库版本不兼容"));
    }
    Ok(())
}

async fn version(c: &mut AsyncPgConnection) -> diesel::QueryResult<i32> {
    // A pre-baseline outbox-only schema has no version table.
    let state = sql_query(
        "SELECT CASE WHEN NOT EXISTS (SELECT 1 FROM pg_catalog.pg_namespace WHERE nspname='mymedia') THEN 0
                     WHEN to_regclass('mymedia.schema_version') IS NULL THEN -1
                     ELSE 1 END AS version",
    )
    .get_result::<Version>(c)
    .await?;
    if state.version != 1 {
        return Ok(state.version);
    }
    stored_version(c).await
}

pub async fn inspect(c: &mut AsyncPgConnection) -> Result<i32> {
    let v = version(c).await.map_err(offline)?;
    if !(0..=CURRENT).contains(&v) {
        return Err(ConnectError::failed_precondition(
            "数据库版本不兼容，请备份旧开发库并使用新的空库初始化",
        ));
    }
    Ok(v)
}

async fn initialize(c: &mut AsyncPgConnection, req: Option<&ConfigureRequest>) -> Result<()> {
    c.transaction::<_, diesel::result::Error, _>(async |conn| {
        conn.batch_execute(
            "SET TRANSACTION ISOLATION LEVEL READ COMMITTED;
            SET LOCAL lock_timeout='4s'; SET LOCAL statement_timeout='6s'",
        )
        .await?;
        conn.batch_execute("SELECT pg_advisory_xact_lock(484917302)")
            .await?;
        // Inspect the catalog only after the previous migrator commits.
        let v = version(conn).await?;
        if !(0..=CURRENT).contains(&v) {
            return Err(diesel::result::Error::RollbackTransaction);
        }
        if v == 0 && req.is_none() {
            return Ok(());
        }
        for previous in v..CURRENT {
            conn.batch_execute(MIGRATIONS[previous as usize]).await?;
            if previous == 0 {
                let req = req.ok_or(diesel::result::Error::RollbackTransaction)?;
                sql_query("INSERT INTO mymedia.settings(server_name,cache_gib) VALUES($1,$2)")
                    .bind::<Text, _>(req.server_name.trim())
                    .bind::<Integer, _>(req.cache_gib as i32)
                    .execute(conn)
                    .await?;
            }
            sql_query("UPDATE mymedia.schema_version SET version=$1 WHERE singleton")
                .bind::<Integer, _>(previous + 1)
                .execute(conn)
                .await?;
            sql_query("INSERT INTO mymedia.upgrade_log(previous,target,build) VALUES($1,$2,$3)")
                .bind::<Integer, _>(previous)
                .bind::<Integer, _>(previous + 1)
                .bind::<Text, _>(env!("CARGO_PKG_VERSION"))
                .execute(conn)
                .await?;
        }
        settings(conn)
            .await
            .map_err(|_| diesel::result::Error::RollbackTransaction)?;
        Ok(())
    })
    .await
    .map_err(|_| {
        ConnectError::failed_precondition("初始化失败，请检查专用库的建表权限、版本和锁等待")
    })
}

pub(crate) async fn upgrade_existing(c: &mut AsyncPgConnection) -> Result<i32> {
    let version = inspect(c).await?;
    if version > 0 && version < CURRENT {
        initialize(c, None).await?;
        require_current(c).await?;
        return Ok(CURRENT);
    }
    Ok(version)
}

fn url(r: &ConfigureRequest) -> Result<String> {
    if r.port == 0
        || r.port > 65535
        || [r.user.as_str(), &r.database, &r.host]
            .iter()
            .any(|v| v.trim().is_empty() || v.len() > 255)
        || !r
            .host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_:".contains(c))
        || r.password.len() > 2048
    {
        return Err(invalid("请检查主机、端口、用户和数据库名称"));
    }
    let quote = |s: &str| s.replace('\\', "\\\\").replace('\'', "\\'");
    Ok(format!(
        "host='{}' port={} user='{}' password='{}' dbname='{}' connect_timeout=3 sslmode=disable",
        r.host,
        r.port,
        quote(&r.user),
        quote(&r.password),
        quote(&r.database)
    ))
}

async fn save(s: &str) -> Result<()> {
    let file = data().join("config/database.conf");
    let tmp = data()
        .join("config")
        .join(format!(".db-{}", std::process::id()));
    let error = |_| ConnectError::internal("无法保存配置，请检查数据目录权限");
    let mut f = tokio::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)
        .await
        .map_err(error)?;
    let result = async {
        f.write_all(s.as_bytes()).await?;
        f.sync_all().await?;
        tokio::fs::hard_link(&tmp, file).await
    }
    .await;
    let _ = tokio::fs::remove_file(tmp).await;
    result.map_err(error)
}

async fn configure(
    configured: &OnceLock<Db>,
    endpoint_slot: &OnceLock<String>,
    r: ConfigureRequest,
) -> Result<()> {
    if !r.apply {
        // Read-only probes may overlap when the user corrects a pending endpoint.
        if let Some(pool) = configured.get() {
            let mut c = connection(pool).await?;
            inspect(&mut c).await?;
        } else {
            let endpoint = url(&r)?;
            let mut c = tokio::time::timeout(
                Duration::from_secs(3),
                AsyncPgConnection::establish(&endpoint),
            )
            .await
            .map_err(offline)?
            .map_err(offline)?;
            inspect(&mut c).await?;
        }
        return Ok(());
    }
    let mut persist = None;
    let pool = match configured.get() {
        Some(db) => db.clone(),
        None => {
            let s = url(&r)?;
            persist = Some(s.clone());
            pool(s)
        }
    };
    let mut c = connection(&pool).await?;
    inspect(&mut c).await?;
    if r.server_name.trim().is_empty()
        || r.server_name.len() > 160
        || !(1..=65536).contains(&r.cache_gib)
    {
        return Err(invalid("请检查服务器名称及缓存容量"));
    }
    initialize(&mut c, Some(&r)).await?;
    if let Some(s) = persist {
        save(&s).await?;
        let _ = endpoint_slot.set(s);
        configured.set(pool).map_err(|_| invalid("数据库已配置"))?;
    }
    Ok(())
}

pub(crate) async fn connection_info(conn: &mut Conn) -> Result<serde_json::Value> {
    #[derive(QueryableByName)]
    struct Details {
        #[diesel(sql_type=Text)]
        host: String,
        #[diesel(sql_type=Integer)]
        port: i32,
        #[diesel(sql_type=Text)]
        username: String,
        #[diesel(sql_type=Text)]
        database: String,
    }
    let row=sql_query("SELECT coalesce(host(inet_server_addr()),'Unix socket') AS host, coalesce(inet_server_port(),current_setting('port')::int) AS port, current_user::text AS username, current_database() AS database")
        .get_result::<Details>(conn).await.map_err(offline)?;
    let managed = env::var("MYMEDIA_DATABASE_URL")
        .ok()
        .filter(|s| !s.is_empty());
    let uri = managed.as_deref().and_then(|s| reqwest::Url::parse(s).ok());
    Ok(serde_json::json!({
        "host":uri.as_ref().and_then(|u|u.host_str()).unwrap_or(&row.host),
        "port":uri.as_ref().and_then(|u|u.port()).map_or(row.port,i32::from),
        "user":row.username, "database":row.database,
        "source":if managed.is_some() {"MYMEDIA_DATABASE_URL".to_owned()}else{data().join("config/database.conf").display().to_string()}
    }))
}

pub(crate) fn uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}
