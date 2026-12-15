use crate::mymedia::v1::ConfigureRequest;
use crate::{System, metrics};
use connectrpc::ConnectError;
use diesel::sql_types::{Integer, Text};
use diesel::{QueryableByName, sql_query};
use diesel_async::{AsyncConnection, SimpleAsyncConnection};
use diesel_async::{
    AsyncPgConnection, RunQueryDsl,
    pooled_connection::{AsyncDieselConnectionManager, bb8::Pool},
};
use std::env;
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

pub const CURRENT: i32 = 15;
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
    metrics::CHECKOUTS.fetch_add(1, Relaxed);
    metrics::WAIT.fetch_add(start.elapsed().as_micros() as u64, Relaxed);
    let mut conn = result.map_err(offline)?;
    conn.set_instrumentation(metrics::instrument);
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
}

pub async fn settings(c: &mut AsyncPgConnection) -> Result<Settings> {
    sql_query("SELECT server_name, cache_gib, scan_limit FROM mymedia.settings WHERE singleton")
        .get_result(c)
        .await
        .map_err(offline)
}

pub async fn require_current(c: &mut AsyncPgConnection) -> Result<()> {
    let v = sql_query("SELECT version FROM mymedia.schema_version WHERE singleton")
        .get_result::<Version>(c)
        .await
        .map_err(offline)?;
    if v.version != CURRENT {
        return Err(ConnectError::failed_precondition("数据库版本不兼容"));
    }
    Ok(())
}

async fn version(c: &mut AsyncPgConnection) -> diesel::QueryResult<i32> {
    let state = sql_query(
        "SELECT COALESCE(MAX(CASE relname WHEN 'schema_version' THEN 2 ELSE 1 END),0) AS version
         FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON c.relnamespace=n.oid
         WHERE n.nspname='mymedia' AND relname IN ('schema_version','outbox') AND relkind='r'",
    )
    .get_result::<Version>(c)
    .await?;
    if state.version != 2 {
        return Ok(state.version);
    }
    Ok(
        sql_query("SELECT version FROM mymedia.schema_version WHERE singleton")
            .get_result::<Version>(c)
            .await?
            .version,
    )
}

pub async fn inspect(c: &mut AsyncPgConnection) -> Result<i32> {
    let v = version(c).await.map_err(offline)?;
    if !(0..=CURRENT).contains(&v) {
        return Err(ConnectError::failed_precondition(
            "数据库版本不兼容，请检查服务版本",
        ));
    }
    Ok(v)
}

pub async fn upgrade(pool: &Db) -> Result<()> {
    let mut c = connection(pool).await?;
    if (2..CURRENT).contains(&inspect(&mut c).await?) {
        initialize(&mut c, None).await?;
    }
    Ok(())
}

async fn initialize(c: &mut AsyncPgConnection, req: Option<&ConfigureRequest>) -> Result<()> {
    c.transaction::<_, diesel::result::Error, _>(async |conn| {
        conn.batch_execute("SET TRANSACTION ISOLATION LEVEL READ COMMITTED;
            SET LOCAL lock_timeout='4s'; SET LOCAL statement_timeout='6s'").await?;
        sql_query("SELECT pg_advisory_xact_lock(484917302)").execute(conn).await?;
        // Inspect the catalog only after the previous migrator commits.
        let v=version(conn).await?;
        if !(0..=CURRENT).contains(&v) {
            return Err(diesel::result::Error::RollbackTransaction);
        }
        if v==0 {
            conn.batch_execute(include_str!("../../../migrations/0001_outbox.sql")).await?;
        }
        if v<2 {
            conn.batch_execute(include_str!("../../../migrations/0002_library.sql")).await?;
            conn.batch_execute("CREATE TABLE mymedia.schema_version(
                singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),version integer NOT NULL);
                INSERT INTO mymedia.schema_version(version) VALUES(2)").await?;
            let req=req.ok_or(diesel::result::Error::RollbackTransaction)?;
            sql_query("INSERT INTO mymedia.settings(server_name,cache_gib) VALUES($1,$2)")
                .bind::<Text,_>(req.server_name.trim())
                .bind::<Integer,_>(req.cache_gib as i32)
                .execute(conn).await?;
        }
        if v<3 {
            conn.batch_execute(include_str!("../../../migrations/0003_scan_retry.sql")).await?;
        }
        if v<4 {
            conn.batch_execute(include_str!("../../../migrations/0004_operations.sql")).await?;
        }
        if v<5 {
            conn.batch_execute(include_str!("../../../migrations/0005_catalog.sql")).await?;
        }
        if v<6 {
            conn.batch_execute(include_str!("../../../migrations/0006_playback.sql")).await?;
        }
        if v<7 {
            conn.batch_execute(include_str!("../../../migrations/0007_local_media.sql")).await?;
        }
        if v<8 {
            conn.batch_execute(include_str!("../../../migrations/0008_bookmarks.sql")).await?;
        }
        if v<9 { conn.batch_execute(include_str!("../../../migrations/0009_shelf.sql")).await?; }
        if v<10 { conn.batch_execute(include_str!("../../../migrations/0010_media_info.sql")).await?; }
        if v<11 { conn.batch_execute(include_str!("../../../migrations/0011_guide.sql")).await?; }
        if v<12 { conn.batch_execute(include_str!("../../../migrations/0012_collections.sql")).await?; }
        if v<13 { conn.batch_execute(include_str!("../../../migrations/0013_versions.sql")).await?; }
        if v<14 { conn.batch_execute(include_str!("../../../migrations/0014_segment_analysis.sql")).await?; }
        if v<15 { conn.batch_execute(include_str!("../../../migrations/0015_subtitles.sql")).await?; }
        if v<CURRENT {
            sql_query("INSERT INTO mymedia.upgrade_log(previous,target,build) VALUES($1,$2,$3)")
                .bind::<Integer,_>(v).bind::<Integer,_>(CURRENT).bind::<Text,_>(env!("CARGO_PKG_VERSION"))
                .execute(conn).await?;
        }
        settings(conn).await.map_err(|_|diesel::result::Error::RollbackTransaction)?;
        Ok(())
    }).await.map_err(|_|ConnectError::failed_precondition("初始化失败，请检查专用库的建表权限、版本和锁等待"))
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
    let file = data().join("database.conf");
    let tmp = data().join(format!(".db-{}", std::process::id()));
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

impl System {
    pub async fn setup(&self, r: ConfigureRequest) -> Result<()> {
        let _permit = self
            .budget
            .try_acquire(false)
            .ok_or_else(|| ConnectError::resource_exhausted("服务繁忙，请稍后重试"))?;
        if !r.apply {
            // Read-only probes may overlap when the user corrects a pending endpoint.
            if let Some(pool) = self.pool.get() {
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
        let _guard = self
            .setup_lock
            .try_lock()
            .map_err(|_| ConnectError::resource_exhausted("正在配置，请稍后再试"))?;
        let mut persist = None;
        let pool = match self.pool.get() {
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
            self.pool.set(pool).map_err(|_| invalid("数据库已配置"))?;
        }
        Ok(())
    }
}
