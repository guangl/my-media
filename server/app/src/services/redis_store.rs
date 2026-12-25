use super::Row;
use crate::db;
use crate::db::{Result, invalid, offline};
use diesel::sql_query;
use diesel_async::RunQueryDsl;
use reqwest::Url;
use std::time::Duration;

pub(crate) fn managed_redis() -> Option<String> {
    std::env::var("MYMEDIA_REDIS_URL")
        .ok()
        .filter(|v| !v.is_empty())
}

pub(super) fn redis_url(endpoint: &str, username: &str, secret: &str) -> Result<String> {
    let bad = || invalid("Redis 地址无效");
    let mut url = Url::parse(endpoint).map_err(|_| bad())?;
    url.set_username(username).map_err(|_| bad())?;
    if !secret.is_empty() {
        url.set_password(Some(secret)).map_err(|_| bad())?;
    }
    Ok(url.into())
}

pub(crate) async fn redis_connection(pool: &db::Db, check: bool) -> Result<Option<String>> {
    if let Some(url) = managed_redis() {
        return Ok(
            (check || std::env::var("MYMEDIA_CACHE_CANDIDATES").as_deref() == Ok("1"))
                .then_some(url),
        );
    }
    let row = sql_query("SELECT * FROM mymedia.services WHERE provider='redis'")
        .load::<Row>(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?
        .pop();
    row.map(|v| redis_url(&v.endpoint, &v.username, &v.secret))
        .transpose()
}

pub(super) async fn redis_probe(url: Option<String>) -> &'static str {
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
