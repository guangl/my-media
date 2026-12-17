use crate::db::{Result, invalid, offline};
use crate::mymedia::v1::{ServiceConfig, ServicesRequest, ServicesResponse};
use crate::{cache, db, metadata::tmdb_auth};
use connectrpc::ConnectError;
use diesel::sql_types::Text;
use diesel::{QueryableByName, sql_query};
use diesel_async::RunQueryDsl;
use reqwest::{Client, Url};
use std::time::Duration;

#[derive(QueryableByName)]
struct Row {
    #[diesel(sql_type=Text)]
    provider: String,
    #[diesel(sql_type=Text)]
    endpoint: String,
    #[diesel(sql_type=Text)]
    username: String,
    #[diesel(sql_type=Text)]
    secret: String,
}

fn validate(r: &ServicesRequest) -> Result<String> {
    let bad = || invalid("请填写有效服务根地址，不能包含凭据、查询参数或片段");
    if r.secret.len() > 4096
        || r.username.len() > 256
        || r.endpoint.len() > 512
        || r.secret.contains(['\r', '\n'])
    {
        return Err(bad());
    }
    match r.provider.as_str() {
        "tmdb" => return Ok("https://api.themoviedb.org".into()),
        "bangumi" => return Ok("https://api.bgm.tv".into()),
        "qbittorrent" | "sublarr" | "ani-rss" => {}
        _ => return Err(invalid("未知服务")),
    }
    let u = Url::parse(r.endpoint.trim()).map_err(|_| bad())?;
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

fn connection_error(error: reqwest::Error, fallback: ConnectError) -> ConnectError {
    if error.is_timeout() {
        ConnectError::deadline_exceeded("第三方服务响应超时")
    } else {
        fallback
    }
}

async fn login(client: &Client, r: &ServicesRequest) -> Result<()> {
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
    let Some(row) = sql_query("SELECT * FROM mymedia.services WHERE provider='qbittorrent'")
        .load::<Row>(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?
        .pop()
    else {
        return Ok(vec![]);
    };
    let r = ServicesRequest {
        endpoint: row.endpoint,
        username: row.username,
        secret: row.secret,
        ..Default::default()
    };
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .cookie_store(true)
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(offline)?;
    login(&client, &r).await?;
    let mut response = client
        .get(format!("{}/api/v2/torrents/info", r.endpoint))
        .query(&[("filter", filter)])
        .send()
        .await
        .and_then(|v| v.error_for_status())
        .map_err(offline)?;
    let mut body = Vec::new();
    while let Some(part) = response.chunk().await.map_err(offline)? {
        if body.len() + part.len() > 16 * 1024 * 1024 {
            return Err(invalid("下载列表过大"));
        }
        body.extend_from_slice(&part);
    }

    #[derive(serde::Deserialize)]
    struct Torrent {
        content_path: std::path::PathBuf,
    }
    let list: Vec<Torrent> = serde_json::from_slice(&body).map_err(offline)?;
    Ok(list
        .into_iter()
        .map(|t| t.content_path)
        .filter(|p| p.is_absolute())
        .collect())
}

async fn probe(r: &ServicesRequest) -> Result<String> {
    let bad = || invalid("服务连接失败，请检查地址、凭据或网络");
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("MyMedia/0.1")
        .cookie_store(true)
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| bad())?;
    let url = &r.endpoint;
    let request = match r.provider.as_str() {
        "tmdb" => tmdb_auth(client.get(format!("{url}/3/authentication")), &r.secret),
        "bangumi" if !r.secret.is_empty() => {
            client.get(format!("{url}/v0/me")).bearer_auth(&r.secret)
        }
        "bangumi" => client.get(format!("{url}/v0/subjects/1")),
        "qbittorrent" => {
            login(&client, r).await?;
            client.get(format!("{url}/api/v2/app/version"))
        }
        "sublarr" => client
            .get(format!("{url}/api/v1/health"))
            .header("X-Api-Key", &r.secret),
        "ani-rss" => client
            .post(format!("{url}/api/listAni"))
            .header("X-Api-Key", &r.secret),
        _ => return Err(bad()),
    };
    let response = request
        .send()
        .await
        .map_err(|error| connection_error(error, bad()))?;
    if r.provider == "tmdb" && response.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(invalid(
            "TMDB 凭据无效或已过期（HTTP 401），请更新 API Key 或读取令牌",
        ));
    }
    if !response.status().is_success()
        || response
            .headers()
            .get("content-type")
            .is_some_and(|v| v.as_bytes().starts_with(b"text/html"))
    {
        return Err(bad());
    }
    let status = response.status().as_u16();
    if r.provider == "ani-rss" {
        let mut response = response;
        let mut data = Vec::new();
        while let Some(part) = response
            .chunk()
            .await
            .map_err(|error| connection_error(error, bad()))?
        {
            if data.len() + part.len() > 4 * 1024 * 1024 {
                return Err(invalid("订阅列表过大，无法核对状态"));
            }
            data.extend_from_slice(&part);
        }
        if serde_json::from_slice::<serde_json::Value>(&data).map_err(|_| bad())?["code"] != 200 {
            return Err(bad());
        }
    }
    Ok(format!("接口可达（HTTP {status}）"))
}

pub async fn handle(pool: &db::Db, mut r: ServicesRequest) -> Result<ServicesResponse> {
    let mut result = String::new();
    if r.action == "redis" {
        result = format!("Redis · {}", cache::redis_probe().await);
    } else if r.action != "list" {
        r.endpoint = validate(&r)?;
        let mut c = db::connection(pool).await?;
        match r.action.as_str() {
            "remove" => {
                sql_query("DELETE FROM mymedia.services WHERE provider=$1")
                    .bind::<Text, _>(&r.provider)
                    .execute(&mut c)
                    .await
                    .map_err(offline)?;
                result = "配置已移除".into();
            }
            "save" | "test" => {
                if r.secret.is_empty() {
                    let previous=sql_query("SELECT * FROM mymedia.services WHERE provider=$1 AND endpoint=$2 AND username=$3")
                        .bind::<Text,_>(&r.provider).bind::<Text,_>(&r.endpoint).bind::<Text,_>(&r.username).load::<Row>(&mut c).await.map_err(offline)?;
                    if let Some(row) = previous.into_iter().next() {
                        r.secret = row.secret;
                    }
                }
                if r.action == "test" {
                    drop(c);
                    result = probe(&r).await?
                } else {
                    sql_query("INSERT INTO mymedia.services(provider,endpoint,username,secret) VALUES($1,$2,$3,$4)
                        ON CONFLICT(provider) DO UPDATE SET endpoint=excluded.endpoint,username=excluded.username,secret=excluded.secret")
                    .bind::<Text,_>(r.provider).bind::<Text,_>(r.endpoint).bind::<Text,_>(r.username).bind::<Text,_>(r.secret)
                    .execute(&mut c).await.map_err(offline)?;
                    result = "配置已保存".into();
                }
            }
            _ => return Err(invalid("未知操作")),
        }
    }
    let mut c = db::connection(pool).await?;
    let services=sql_query("SELECT provider,endpoint,username,CASE WHEN secret='' THEN '' ELSE '*' END AS secret FROM mymedia.services ORDER BY provider")
        .load::<Row>(&mut c).await.map_err(offline)?.into_iter().map(|r|ServiceConfig{provider:r.provider,endpoint:r.endpoint,username:r.username,has_secret:!r.secret.is_empty(),..Default::default()}).collect();
    Ok(ServicesResponse {
        services,
        result,
        ..Default::default()
    })
}
