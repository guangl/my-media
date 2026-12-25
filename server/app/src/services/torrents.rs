use super::{Row, connection_error, managed_request, validate};
use crate::db;
use crate::db::{Result, invalid, offline};
use crate::mymedia::v1::ServicesRequest;
use diesel::sql_query;
use diesel_async::RunQueryDsl;
use reqwest::{Client, StatusCode};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

pub(super) async fn login(client: &Client, r: &ServicesRequest) -> Result<()> {
    let url = &r.endpoint;
    let bad = || invalid("下载器登录失败");
    if !r.username.is_empty() {
        let response = client
            .post(format!("{url}/api/v2/auth/login"))
            .form(&[("username", &r.username), ("password", &r.secret)])
            .send()
            .await
            .map_err(|error| connection_error(error, bad()))?;
        if !response.status().is_success()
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
pub async fn downloads(pool: &db::Db) -> Result<Vec<std::path::PathBuf>> {
    torrents(pool, "incomplete").await
}
pub(crate) async fn torrents(pool: &db::Db, filter: &str) -> Result<Vec<std::path::PathBuf>> {
    let r = if let Some(mut request) = managed_request("qbittorrent") {
        request.endpoint = validate(&request)?;
        request
    } else {
        let Some(row) = sql_query("SELECT * FROM mymedia.services WHERE provider='qbittorrent'")
            .load::<Row>(&mut db::connection(pool).await?)
            .await
            .map_err(offline)?
            .pop()
        else {
            return Ok(vec![]);
        };
        ServicesRequest {
            endpoint: row.endpoint,
            username: row.username,
            secret: row.secret,
            ..Default::default()
        }
    };
    // Cache only the authenticated cookie jar. A fresh torrent list protects
    // every file operation, even when several are queued in the same scan.
    static SESSION: Mutex<Option<(blake3::Hash, Client, Instant)>> = Mutex::const_new(None);
    let mut key = blake3::Hasher::new();
    for part in [&r.endpoint, &r.username, &r.secret] {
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

pub(super) async fn read_torrents(
    client: &Client,
    r: &ServicesRequest,
    filter: &str,
    reused: bool,
) -> Result<Vec<std::path::PathBuf>> {
    let list = || async {
        client
            .get(format!("{}/api/v2/torrents/info", r.endpoint))
            .query(&[("filter", filter)])
            .send()
            .await
            .map_err(|e| connection_error(e, invalid("无法连接 qBittorrent，请检查地址和网络")))
    };
    let mut response = list().await?;
    if reused
        && !r.username.is_empty()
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
