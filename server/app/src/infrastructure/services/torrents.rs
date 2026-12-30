use super::managed::setting;
use crate::infrastructure::db::{Result, invalid, offline};
use connectrpc::ConnectError;
use reqwest::{Client, StatusCode, Url};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

pub(super) const NAME: &str = "qbittorrent";

struct Connection {
    endpoint: String,
    secret: String,
}

pub(super) fn managed_secret() -> Option<bool> {
    enabled().then(|| setting("MYMEDIA_INTEGRATIONS_TOKEN").is_some())
}

fn enabled() -> bool {
    mymedia_peers::enabled("MYMEDIA_QBITTORRENT_ENABLED")
}

fn managed() -> Result<Connection> {
    if !enabled() {
        return Err(invalid("未配置 qBittorrent"));
    }
    let (endpoint, secret) = mymedia_peers::integration("protection").map_err(invalid)?;
    Ok(Connection {
        endpoint: validate(&endpoint)?,
        secret,
    })
}

pub(super) fn validate(endpoint: &str) -> Result<String> {
    let bad = || invalid("集成服务必须是有效的服务根地址，不能包含凭据、查询参数或片段");
    let u = Url::parse(endpoint.trim()).map_err(|_| bad())?;
    if !matches!(u.scheme(), "https" | "http")
        || !u.has_host()
        || u.password().is_some()
        || !u.username().is_empty()
        || u.query().is_some()
        || u.fragment().is_some()
    {
        return Err(bad());
    }
    Ok(u.as_str().trim_end_matches('/').into())
}

fn adapter_error(reason: &str, fallback: ConnectError) -> ConnectError {
    if reason == mymedia_peers::adapter::TIMEOUT {
        ConnectError::deadline_exceeded(reason.to_owned())
    } else {
        fallback
    }
}

fn connection_error(error: reqwest::Error, fallback: ConnectError) -> ConnectError {
    if error.is_timeout() {
        ConnectError::deadline_exceeded("第三方服务响应超时")
    } else {
        fallback
    }
}

pub(super) async fn probe(client: &Client) -> Result<String> {
    let r = managed()?;
    login(client, &r).await?;
    read_torrents(client, &r, "incomplete", false).await?;
    Ok("qBittorrent 连接成功，可读取下载列表".into())
}

async fn login(client: &Client, r: &Connection) -> Result<()> {
    let url = &r.endpoint;
    let bad = || invalid("下载器登录失败");
    {
        let response = mymedia_peers::adapter::send(
            client
                .post(format!("{url}/api/v2/auth/login"))
                .bearer_auth(&r.secret),
        )
        .await
        .map_err(|e| adapter_error(e, bad()))?;
        if response.status() == StatusCode::NO_CONTENT {
            return mymedia_peers::adapter::qb_session(response.headers())
                .map(|_| ())
                .ok_or_else(bad);
        }
        if response.status() != StatusCode::OK
            || response.content_length().is_none_or(|n| n > 64)
            || response
                .text()
                .await
                .map_err(|error| connection_error(error, bad()))?
                .trim()
                != "Ok."
        {
            return Err(bad());
        }
    }
    Ok(())
}

// Only compare complete path components within the server's mount namespace.
pub(crate) async fn downloads() -> Result<Vec<std::path::PathBuf>> {
    torrents("incomplete").await
}
pub(crate) async fn torrents(filter: &str) -> Result<Vec<std::path::PathBuf>> {
    if !enabled() {
        return Ok(vec![]);
    }
    let r = managed()?;
    // Cache only the authenticated cookie jar. A fresh torrent list protects
    // every file operation, even when several are queued in the same scan.
    static SESSION: Mutex<Option<(blake3::Hash, Client, Instant)>> = Mutex::const_new(None);
    let mut key = blake3::Hasher::new();
    for part in [&r.endpoint, &r.secret] {
        key.update(&(part.len() as u64).to_le_bytes());
        key.update(part.as_bytes());
    }
    let key = key.finalize();
    let mut session = SESSION.lock().await;
    let reused = session
        .as_ref()
        .is_some_and(|(saved, _, at)| *saved == key && at.elapsed() < Duration::from_secs(900));
    if !reused {
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .cookie_store(true)
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(offline)?;
        login(&client, &r).await?;
        *session = Some((key, client, Instant::now()));
    }
    let client = session.as_ref().unwrap().1.clone();
    drop(session);
    read_torrents(&client, &r, filter, reused).await
}

async fn read_torrents(
    client: &Client,
    r: &Connection,
    filter: &str,
    reused: bool,
) -> Result<Vec<std::path::PathBuf>> {
    let list = || async {
        mymedia_peers::adapter::send(
            client
                .get(format!("{}/api/v2/torrents/info", r.endpoint))
                .bearer_auth(&r.secret)
                .query(&[("filter", filter)]),
        )
        .await
        .map_err(|e| adapter_error(e, invalid("无法连接 qBittorrent，请检查地址和网络")))
    };
    let mut response = list().await?;
    if reused
        && matches!(
            response.status(),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        )
    {
        login(client, r).await?;
        response = list().await?;
    }
    if !response.status().is_success() {
        return Err(invalid(&format!(
            "无法读取下载列表（HTTP {}），请检查地址和登录权限",
            response.status().as_u16()
        )));
    }
    let mut body = Vec::new();
    while let Some(part) = response
        .chunk()
        .await
        .map_err(|e| connection_error(e, invalid("读取下载列表失败")))?
    {
        if body.len() + part.len() > 16 * 1024 * 1024 {
            return Err(invalid("下载列表过大"));
        }
        body.extend_from_slice(&part);
    }

    #[derive(serde::Deserialize)]
    struct Torrent {
        content_path: std::path::PathBuf,
    }
    let list: Vec<Torrent> = serde_json::from_slice(&body)
        .map_err(|_| invalid("未收到有效的下载列表，请确认地址指向 qBittorrent Web API"))?;
    Ok(list
        .into_iter()
        .map(|t| t.content_path)
        .filter(|p| p.is_absolute())
        .collect())
}
