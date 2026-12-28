use crate::{
    infrastructure::db, infrastructure::db::Database, infrastructure::db::TextRow,
    monitoring::metrics,
};
use diesel::{
    QueryableByName, sql_query,
    sql_types::{BigInt, Text},
};
use diesel_async::RunQueryDsl;
use reqwest::{Client, Url, redirect::Policy};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::{env, time::Duration};

#[cfg(test)]
#[path = "../../../../tests/app/monitoring/notifications/tests.rs"]
mod tests;

#[derive(Default)]
struct Config {
    base: String,
    key: String,
    tag: String,
    success: bool,
    failure: bool,
    metadata_failure: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Change {
    action: String,
}
type Result<T> = std::result::Result<T, &'static str>;

fn base() -> Result<String> {
    let raw = env::var("MYMEDIA_APPRISE_URL").unwrap_or_default();
    let u = Url::parse(raw.trim()).map_err(|_| "Apprise 地址无效")?;
    if !matches!(u.scheme(), "http" | "https")
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
    {
        return Err("Apprise 地址无效");
    }
    Ok(u.as_str().trim_end_matches('/').to_owned())
}

fn load() -> Result<Config> {
    let setting = |name| env::var(name).unwrap_or_default().trim().to_owned();
    let key = setting("MYMEDIA_APPRISE_KEY");
    if key.is_empty() {
        return Ok(Config::default());
    }
    let tag = setting("MYMEDIA_APPRISE_TAG");
    if !valid(&key) || (!tag.is_empty() && !valid(&tag)) {
        return Err("Apprise 密钥或标签无效");
    }
    Ok(Config {
        base: base()?,
        key,
        tag,
        success: setting("MYMEDIA_APPRISE_SUCCESS") == "1",
        failure: setting("MYMEDIA_APPRISE_FAILURE") == "1",
        metadata_failure: setting("MYMEDIA_APPRISE_METADATA_FAILURE") == "1",
    })
}

fn valid(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub(crate) async fn manage(change: Option<Change>) -> Result<Value> {
    let c = load()?;
    if let Some(request) = change {
        if request.action != "test" || c.key.is_empty() {
            return Err("仅支持测试已配置的 Apprise 服务");
        }
        send(&c, "info", "片屿 通知测试").await?;
    }
    Ok(json!({
        "configured": !c.key.is_empty(),
        "enabled": c.success || c.failure || c.metadata_failure,
        "success": c.success,
        "failure": c.failure,
        "metadataFailure": c.metadata_failure,
    }))
}

async fn send(c: &Config, kind: &str, body: &str) -> Result<()> {
    let mut payload = json!({"title":"片屿","body":body,"type":kind});
    if !c.tag.is_empty() {
        payload["tag"] = json!(c.tag);
    }
    let client = Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|_| "通知客户端不可用")?;
    let res = client
        .post(format!("{}/notify/{}", c.base, c.key))
        .json(&payload)
        .send()
        .await
        .map_err(|_| "无法连接 Apprise")?;
    if !res.status().is_success() {
        return Err("Apprise 未接受通知，请检查配置密钥和标签");
    }
    Ok(())
}

#[derive(QueryableByName)]
struct Notice {
    #[diesel(sql_type=BigInt)]
    id: i64,
    #[diesel(sql_type=Text)]
    category: String,
    #[diesel(sql_type=Text)]
    library: String,
    #[diesel(sql_type=Text)]
    reason: String,
}

// A short lease also recovers deliveries interrupted by service upgrades.
async fn deliver(pool: &db::Db) -> db::Result<bool> {
    let batch=sql_query("WITH first AS (SELECT * FROM mymedia.notice WHERE due<=now() ORDER BY due LIMIT 1 FOR UPDATE SKIP LOCKED),
 picked AS (SELECT n.id FROM mymedia.notice n JOIN first f USING(category,library)
 WHERE n.due<=now() OR (n.attempts=0 AND n.created<=now() AND n.category NOT LIKE '%扫描%')
 ORDER BY n.due LIMIT 500 FOR UPDATE OF n SKIP LOCKED)
 UPDATE mymedia.notice SET due=now()+interval '1 minute',attempts=attempts+1,status='发送中'
 WHERE id IN (SELECT id FROM picked) RETURNING id,category,library,reason")
 .load::<Notice>(&mut *db::connection(pool).await?).await.map_err(db::offline)?;
    let Some(first) = batch.first() else {
        return Ok(false);
    };
    let category = &first.category;
    let library = &first.library;
    let ids: Vec<_> = batch.iter().map(|n| n.id).collect();
    let reasons: BTreeSet<_> = batch.iter().map(|n| n.reason.as_str()).collect();
    let reason = reasons.into_iter().take(3).collect::<Vec<_>>().join("\n");
    let result = match load() {
        Ok(c) => {
            let (enabled, kind) = match category.as_str() {
                "扫描完成" => (c.success, "success"),
                "部分扫描" => (c.success, "warning"),
                category
                    if metadata_providers::refresh::workflow::NOTICE_CATEGORIES
                        .contains(&category) =>
                {
                    (c.metadata_failure, "failure")
                }
                _ => (c.failure, "failure"),
            };
            if enabled {
                let body = if category.contains("扫描") {
                    format!("{library} {reason}")
                } else {
                    format!(
                        "{library} {category}，共 {} 项\n{reason}\n详情见后台任务",
                        ids.len()
                    )
                };
                send(&c, kind, &body).await.map(|_| "已发送")
            } else {
                Ok("未启用")
            }
        }
        Err(_) => Err("读取通知配置失败"),
    };
    let (state, error) = match result {
        Ok(s) => (s, ""),
        Err(e) => ("等待重试", e),
    };
    sql_query("UPDATE mymedia.notice SET status=CASE WHEN $2<>'' AND attempts>=6 THEN '发送失败' ELSE $1 END,error=$2,
 due=CASE WHEN $2<>'' AND attempts<6 THEN now()+interval '30 seconds'*power(3,attempts-1) END
 WHERE status='发送中' AND id=ANY($3)")
 .bind::<Text,_>(state).bind::<Text,_>(error).bind::<diesel::sql_types::Array<diesel::sql_types::BigInt>,_>(ids).execute(&mut db::connection(pool).await?).await.map_err(db::offline)?;
    Ok(true)
}

async fn disk(pool: &db::Db) -> db::Result<()> {
    let space = metrics::report::storage().await;
    if let (Some(free), Some(total)) = (space["free"].as_u64(), space["total"].as_u64())
        && free < total / 20
    {
        sql_query("INSERT INTO mymedia.notice(category,library,reason) SELECT '磁盘容量告警','片屿','数据目录剩余空间不足 5%' WHERE NOT EXISTS (SELECT FROM mymedia.notice WHERE category='磁盘容量告警' AND created>now()-interval '1 day')").execute(&mut db::connection(pool).await?).await.map_err(db::offline)?;
    }
    sql_query("DELETE FROM mymedia.notice WHERE due IS NULL AND created<now()-interval '90 days'")
        .execute(&mut db::connection(pool).await?)
        .await
        .map_err(db::offline)?;
    Ok(())
}
// A notification can arrive before a retry is due. Also wake on its deadline
// and periodically recheck in case the listener lost its connection.
async fn next_delivery(pool: &db::Db) -> db::Result<Duration> {
    let row = sql_query(
        "SELECT least(30000, greatest(250, coalesce(
            ceil(extract(epoch from min(due)-now())*1000),30000)))::text AS data
         FROM mymedia.notice WHERE due IS NOT NULL",
    )
    .get_result::<TextRow>(&mut *db::connection(pool).await?)
    .await
    .map_err(db::offline)?;
    Ok(Duration::from_millis(
        row.data.parse().map_err(db::offline)?,
    ))
}

pub(crate) async fn monitor(database: Arc<Database>) {
    let mut next = tokio::time::Instant::now();
    loop {
        let mut wait = Duration::from_secs(2);
        if let Ok(pool) = database.ready().await {
            if tokio::time::Instant::now() >= next {
                if disk(pool).await.is_err() {
                    tracing::warn!("disk check failed");
                }
                next = tokio::time::Instant::now() + Duration::from_secs(1800);
            }
            match deliver(pool).await {
                Ok(true) => continue,
                Err(_) => tracing::warn!("notification queue unavailable"),
                Ok(false) => wait = next_delivery(pool).await.unwrap_or(wait),
            }
        }
        let _ = tokio::time::timeout(wait, database.wake.notices.notified()).await;
    }
}
