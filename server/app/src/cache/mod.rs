use crate::db::{self, Result, invalid, offline};
use crate::mymedia::v1::UpdateSettingsRequest;
use diesel::sql_query;
use diesel::sql_types::{Integer, Text};
use diesel_async::RunQueryDsl;
use std::env;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

pub(crate) mod candidates;
pub(crate) mod reads;

pub static SIZE: AtomicU64 = AtomicU64::new(0);
static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
pub fn path() -> PathBuf {
    env::var_os("MYMEDIA_CACHE_DIR")
        .filter(|x| !x.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| db::data().join("cache"))
        .join("mymedia-derived")
}

pub async fn trim(limit: i32) -> Result<()> {
    let _guard = LOCK.lock().await;
    tokio::task::spawn_blocking(move || prune(&path(), (limit as u64) << 30))
        .await
        .map_err(offline)?
        .map_err(|_| invalid("无法清理缓存，请检查缓存目录权限"))?;
    Ok(())
}

fn prune(dir: &std::path::Path, limit: u64) -> std::io::Result<()> {
    if !dir.symlink_metadata()?.is_dir() {
        return Err(std::io::Error::other("invalid cache"));
    }
    let mut entries = Vec::new();
    let mut size = 0;
    for f in std::fs::read_dir(dir)? {
        let f = f?;
        if !f.file_type()?.is_file() {
            continue;
        }
        let m = f.metadata()?;
        size += m.len();
        entries.push((m.modified()?, m.len(), f.path()));
    }
    entries.sort_unstable();
    for (_, bytes, p) in entries {
        if size <= limit && limit != 0 {
            break;
        }
        std::fs::remove_file(p)?;
        size -= bytes;
    }
    SIZE.store(size, Relaxed);
    Ok(())
}

pub async fn save(mut c: db::Conn, r: UpdateSettingsRequest) -> Result<()> {
    if r.clear_cache {
        candidates::invalidate();
        drop(c);
        return trim(0).await;
    }
    // Clients predating the playback policy omit both fields. Preserve the current pair.
    if !(r.playback_cache_mode.is_empty() && r.playback_cache_mib == 0)
        && (!matches!(r.playback_cache_mode.as_str(), "memory" | "disk" | "hybrid")
            || !(16..=2048).contains(&r.playback_cache_mib))
    {
        return Err(invalid(
            "请选择有效的播放缓存模式，容量范围为 16 到 2048 MiB",
        ));
    }
    if !matches!(
        r.completion_mode.as_str(),
        "" | "next" | "stop" | "exit" | "one" | "loop" | "shuffle"
    ) || !matches!(r.subtitle_mode.as_str(), "" | "zh" | "off")
    {
        return Err(invalid("请检查片尾操作和字幕模式"));
    }
    if r.server_name.trim().is_empty()
        || r.server_name.len() > 160
        || !(1..=65536).contains(&r.cache_gib)
        || !(1..=4).contains(&r.scan_limit)
    {
        return Err(invalid("请检查服务器名称、缓存上限和扫描并发数"));
    }
    sql_query(
        "UPDATE mymedia.settings SET server_name=$1,cache_gib=$2,scan_limit=$3,
         playback_cache_mode=coalesce(nullif($4,''),playback_cache_mode),
         playback_cache_mib=coalesce(nullif($5,0),playback_cache_mib),
         completion_mode=coalesce(nullif($6,''),completion_mode),
         subtitle_mode=coalesce(nullif($7,''),subtitle_mode) WHERE singleton",
    )
    .bind::<Text, _>(r.server_name.trim())
    .bind::<Integer, _>(r.cache_gib as i32)
    .bind::<Integer, _>(r.scan_limit as i32)
    .bind::<Text, _>(r.playback_cache_mode)
    .bind::<Integer, _>(r.playback_cache_mib as i32)
    .bind::<Text, _>(r.completion_mode)
    .bind::<Text, _>(r.subtitle_mode)
    .execute(&mut c)
    .await
    .map_err(offline)?;
    drop(c);
    trim(r.cache_gib as i32).await
}
// Exercise a single short-lived key. Never enumerate or purge the shared instance.
pub async fn redis_probe(url: Option<String>) -> &'static str {
    let Some(url) = url else {
        return "未启用";
    };
    let probe = async {
        let mut c = redis::Client::open(url)?
            .get_multiplexed_async_connection()
            .await?;
        let key = format!(
            "mymedia:v1:probe:{}:{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        );
        let ok = redis::cmd("SET")
            .arg(&key)
            .arg("ok")
            .arg("EX")
            .arg(30)
            .arg("NX")
            .query_async::<Option<String>>(&mut c)
            .await?;
        if ok.is_none() {
            return Ok(false);
        }
        let value = redis::cmd("GET")
            .arg(&key)
            .query_async::<String>(&mut c)
            .await?;
        redis::cmd("DEL")
            .arg(key)
            .query_async::<usize>(&mut c)
            .await?;
        Ok::<_, redis::RedisError>(value == "ok")
    };
    if matches!(
        tokio::time::timeout(Duration::from_millis(500), probe).await,
        Ok(Ok(true))
    ) {
        "读写正常"
    } else {
        "不可用，已跳过"
    }
}
