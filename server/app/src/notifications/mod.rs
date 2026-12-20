use crate::db;
use reqwest::{Client, Url, redirect::Policy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, env, io::ErrorKind, time::Duration};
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
    match fs::read(db::data().join("apprise.json")).await {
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
    let tmp = db::data().join(format!(".apprise-{}", std::process::id()));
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
        fs::rename(&tmp, db::data().join("apprise.json")).await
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

pub(crate) fn scan(name: String, files: i32, failed: bool, partial: bool) {
    tokio::spawn(async move {
        let Ok(c) = load().await else {
            tracing::warn!("cannot read Apprise config");
            return;
        };
        if !c.enabled || !(if failed { c.failure } else { c.success }) {
            return;
        }
        let (kind, body) = if failed {
            ("failure", format!("{name} 扫描失败，详情见扫描任务"))
        } else if partial {
            (
                "warning",
                format!("{name} 已扫描 {files} 个文件，已跳过离线目录"),
            )
        } else {
            ("success", format!("{name} 扫描完成，共 {files} 个文件"))
        };
        if let Err(error) = send(&c, kind, &body).await {
            tracing::warn!(error, "Apprise delivery failed");
        }
    });
}

// One summary per library per burst. Never send a file path, title or credential.
pub(crate) fn metadata_failure(library: String, reason: String) {
    static PENDING: Mutex<BTreeMap<String, BTreeMap<String, usize>>> =
        Mutex::const_new(BTreeMap::new());
    tokio::spawn(async move {
        {
            let mut pending = PENDING.lock().await;
            let batch = pending.entry(library.clone()).or_default();
            let first = batch.is_empty();
            *batch.entry(reason).or_default() += 1;
            if !first {
                return;
            }
        }
        tokio::time::sleep(Duration::from_secs(15)).await;
        let Some(batch) = PENDING.lock().await.remove(&library) else {
            return;
        };
        let Ok(c) = load().await else {
            tracing::warn!("cannot read Apprise config");
            return;
        };
        if !c.enabled || !c.metadata_failure.unwrap_or(c.failure) {
            return;
        }
        let count: usize = batch.values().sum();
        let samples = batch
            .iter()
            .take(3)
            .map(|(reason, n)| format!("{n} 项 · {reason}"))
            .collect::<Vec<_>>()
            .join("\n");
        let body = format!(
            "{library} 元数据采集失败，共 {count} 项\n{samples}\n请在后台任务的元数据刷新中查看详情。"
        );
        if let Err(error) = send(&c, "failure", &body).await {
            tracing::warn!(error, "Apprise metadata delivery failed");
        }
    });
}
