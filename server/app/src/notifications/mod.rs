use crate::{db, db::Database, db::TextRow, metrics};
use diesel::{OptionalExtension, sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use reqwest::{Client, Url, redirect::Policy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::{env, io::ErrorKind, time::Duration};
use tokio::{fs, io::AsyncWriteExt, sync::Mutex};

#[cfg(test)]
mod tests;

#[derive(Deserialize, Serialize, Default)]
struct Config {
    base: String,
    key: String,
    tag: String,
    success: bool,
    failure: bool,
    #[serde(default, rename = "metadataFailure")]
    metadata_failure: Option<bool>,
    enabled: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Change {
    action: String,
    key: String,
    tag: String,
    success: bool,
    failure: bool,
    #[serde(default, rename = "metadataFailure")]
    metadata_failure: Option<bool>,
    enabled: bool,
}
type Result<T> = std::result::Result<T, &'static str>;

fn base() -> Result<String> {
    let raw = env::var("MYMEDIA_APPRISE_URL").unwrap_or_else(|_| "http://apprise:8000".into());
    let u = Url::parse(&raw).map_err(|_| "Apprise 地址无效")?;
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

async fn load() -> Result<Config> {
    let base = base()?;
    match fs::read(db::data().join("config/apprise.json")).await {
        Ok(data) => {
            let c: Config = serde_json::from_slice(&data).map_err(|_| "通知配置损坏")?;
            if c.base == base {
                return Ok(c);
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(_) => return Err("无法读取通知设置"),
    }
    Ok(Config {
        base,
        ..Config::default()
    })
}

async fn store(c: &Config) -> Result<()> {
    let tmp = db::data()
        .join("config")
        .join(format!(".apprise-{}", std::process::id()));
    let bytes = serde_json::to_vec(c).map_err(|_| "无法编码通知设置")?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .await
        .map_err(|_| "无法创建通知设置")?;
    let result = async {
        file.write_all(&bytes).await?;
        file.sync_all().await?;
        fs::rename(&tmp, db::data().join("config/apprise.json")).await
    }
    .await;
    if result.is_err() {
        let _ = fs::remove_file(tmp).await;
    }
    result.map_err(|_| "无法保存通知设置")
}

fn valid(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub(crate) async fn manage(change: Option<Change>) -> Result<Value> {
    static LOCK: Mutex<()> = Mutex::const_new(());
    let _guard = LOCK.lock().await;
    let mut c = load().await?;
    if let Some(r) = change {
        if r.action == "clear" {
            c = Config {
                base: c.base,
                ..Config::default()
            };
            store(&c).await?;
        } else {
            if !r.key.trim().is_empty() {
                c.key = r.key.trim().into();
            }
            c.tag = r.tag.trim().into();
            if !valid(&c.key) || (!c.tag.is_empty() && !valid(&c.tag)) {
                return Err("配置密钥和标签仅支持英文、数字、下划线或短横线");
            }
            c.enabled = r.enabled;
            c.success = r.success;
            c.failure = r.failure;
            c.metadata_failure = r.metadata_failure.or(c.metadata_failure);
            match r.action.as_str() {
                "test" => send(&c, "info", "MyMedia 通知测试").await?,
                "save"
                    if c.enabled
                        && !(c.success || c.failure || c.metadata_failure.unwrap_or(false)) =>
                {
                    return Err("请选择通知事件");
                }
                "save" => store(&c).await?,
                _ => return Err("无效操作"),
            }
        }
    }
    Ok(
        json!({"base":c.base,"configured":!c.key.is_empty(),"tag":c.tag,"enabled":c.enabled,"success":c.success,"failure":c.failure,"metadataFailure":c.metadata_failure.unwrap_or(c.failure)}),
    )
}

async fn send(c: &Config, kind: &str, body: &str) -> Result<()> {
    let mut payload = json!({"title":"MyMedia","body":body,"type":kind});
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

// A short lease also recovers deliveries interrupted by service upgrades.
async fn deliver(pool: &db::Db) -> db::Result<bool> {
    let batch=sql_query("WITH first AS (SELECT * FROM mymedia.notice WHERE due<=now() ORDER BY due LIMIT 1 FOR UPDATE SKIP LOCKED),
 picked AS (SELECT n.id FROM mymedia.notice n JOIN first f USING(category,library)
 WHERE n.due<=now() OR (n.attempts=0 AND n.created<=now() AND n.category NOT LIKE '%扫描%')
 ORDER BY n.due LIMIT 500 FOR UPDATE OF n SKIP LOCKED),
 leased AS (UPDATE mymedia.notice SET due=now()+interval '1 minute',attempts=attempts+1,status='发送中'
 WHERE id IN (SELECT id FROM picked) RETURNING *)
 SELECT json_build_array(category,library,array_to_string((array_agg(DISTINCT reason))[1:3],E'\\n'),json_agg(id))::text data FROM leased GROUP BY category,library")
 .get_result::<TextRow>(&mut db::connection(pool).await?).await.optional().map_err(db::offline)?;
    let Some(row) = batch else { return Ok(false) };
    let (category, library, reason, ids): (String, String, String, Vec<i64>) =
        serde_json::from_str(&row.data).map_err(db::offline)?;
    let result = match load().await {
        Ok(c) => {
            let (enabled, kind) = match category.as_str() {
                "扫描完成" => (c.success, "success"),
                "部分扫描" => (c.success, "warning"),
                "元数据采集失败" | "映射冲突" | "未匹配" => {
                    (c.metadata_failure.unwrap_or(c.failure), "failure")
                }
                _ => (c.failure, "failure"),
            };
            if c.enabled && enabled {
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
 WHERE status='发送中' AND id IN (SELECT json_array_elements_text($3::json)::bigint)")
 .bind::<Text,_>(state).bind::<Text,_>(error).bind::<Text,_>(json!(ids).to_string()).execute(&mut db::connection(pool).await?).await.map_err(db::offline)?;
    Ok(true)
}

async fn disk(pool: &db::Db) -> db::Result<()> {
    let space = metrics::report::storage().await;
    if let (Some(free), Some(total)) = (space["free"].as_u64(), space["total"].as_u64())
        && free < total / 20
    {
        sql_query("INSERT INTO mymedia.notice(category,library,reason) SELECT '磁盘容量告警','MyMedia','数据目录剩余空间不足 5%' WHERE NOT EXISTS (SELECT FROM mymedia.notice WHERE category='磁盘容量告警' AND created>now()-interval '1 day')").execute(&mut db::connection(pool).await?).await.map_err(db::offline)?;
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
    .get_result::<TextRow>(&mut db::connection(pool).await?)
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
