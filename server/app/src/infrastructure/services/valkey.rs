use super::managed::setting;
use crate::infrastructure::db::{Result, invalid};
use reqwest::Url;
use std::time::Duration;

pub(super) const NAME: &str = "valkey";

pub(super) fn managed_secret() -> Option<bool> {
    let url = parse(&address()?).ok()?;
    Some(url.password().is_some_and(|password| !password.is_empty()))
}

fn address() -> Option<String> {
    setting("MYMEDIA_VALKEY_URL")
}

pub(super) fn parse(endpoint: &str) -> Result<Url> {
    let bad = || invalid("请使用 valkey://主机:6379/0");
    let u = Url::parse(endpoint.trim()).map_err(|_| bad())?;
    let database = u.path().strip_prefix('/').unwrap_or(u.path());
    if u.scheme() != NAME
        || !u.has_host()
        || u.port() == Some(0)
        || u.query().is_some()
        || u.fragment().is_some()
        || (!database.is_empty() && database.parse::<u32>().is_err())
    {
        return Err(bad());
    }
    Ok(u)
}

pub(crate) fn valkey_connection() -> Option<String> {
    if std::env::var("MYMEDIA_CACHE_CANDIDATES").as_deref() != Ok("1") {
        return None;
    }
    parse(&address()?).ok().map(Into::into)
}

pub(super) async fn verify() -> Result<String> {
    if probe().await? == "读写正常" {
        Ok("Valkey 读写正常".into())
    } else {
        Err(invalid("Valkey 读写失败，请检查地址、凭据及读写权限"))
    }
}

pub(super) async fn probe() -> Result<&'static str> {
    let Some(raw) = address() else {
        return Ok("未启用");
    };
    let url = parse(&raw)?.to_string();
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
        Ok("读写正常")
    } else {
        Ok("不可用，已跳过")
    }
}
