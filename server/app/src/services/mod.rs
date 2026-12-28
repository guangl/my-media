use crate::db;
use crate::db::{Result, invalid, offline};
use crate::mymedia::v1::{ServiceConfig, ServicesRequest, ServicesResponse};
use connectrpc::ConnectError;
use diesel::sql_types::Text;
use diesel::{QueryableByName, sql_query};
use diesel_async::RunQueryDsl;
use managed::managed_request;
pub(crate) use managed::{managed_key, managed_services};
use metadata_providers::providers::tmdb_auth;
pub(crate) use redis_store::{managed_redis, redis_connection};
use redis_store::{redis_probe, redis_url};
use reqwest::{Client, Url};
use std::time::Duration;
pub use torrents::downloads;
pub(crate) use torrents::torrents;
use torrents::{login, read_torrents};

mod managed;
mod redis_store;
mod torrents;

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
        "redis" => {
            let u = Url::parse(r.endpoint.trim()).map_err(|_| bad())?;
            if u.scheme() != "redis"
                || !u.has_host()
                || u.password().is_some()
                || !u.username().is_empty()
                || u.query().is_some()
                || u.fragment().is_some()
                || u.port() == Some(0)
                || !matches!(u.path(), "" | "/")
                    && u.path()
                        .strip_prefix('/')
                        .and_then(|v| v.parse::<u32>().ok())
                        .is_none()
            {
                return Err(invalid(
                    "请使用 redis://主机:6379/0，用户名和密码请分开填写",
                ));
            }
            return Ok(u.to_string());
        }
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
            read_torrents(&client, r, "incomplete", false).await?;
            return Ok("qBittorrent 连接成功，可读取下载列表".into());
        }
        "redis" => {
            let url = redis_url(url, &r.username, &r.secret)?;
            return if redis_probe(Some(url)).await == "读写正常" {
                Ok("Redis 读写正常".into())
            } else {
                Err(invalid("Redis 读写失败，请检查地址、凭据及读写权限"))
            };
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
    if matches!(r.provider.as_str(), "tmdb" | "bangumi") {
        let mut response = response;
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| connection_error(e, bad()))?
        {
            if body.len() + chunk.len() > 1024 * 1024 {
                return Err(bad());
            }
            body.extend_from_slice(&chunk);
        }
        let data: serde_json::Value = serde_json::from_slice(&body).map_err(|_| bad())?;
        if (r.provider == "tmdb" && data["success"] != true)
            || (r.provider == "bangumi" && data["id"].as_u64().is_none())
        {
            return Err(bad());
        }
        return Ok("接口验证成功".into());
    }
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
        result = format!(
            "Redis · {}",
            redis_probe(redis_connection(pool, true).await?).await
        );
    } else if r.action != "list" {
        if r.provider == "redis" && managed_redis().is_some() {
            return Err(invalid("Redis 由服务端环境变量管理"));
        }
        let managed = managed_request(&r.provider);
        let use_saved_secret = managed.is_none() && r.secret.is_empty();
        if let Some(request) = managed {
            if r.action != "test" {
                return Err(invalid("该服务由服务端环境变量管理"));
            }
            r = ServicesRequest {
                action: r.action,
                ..request
            };
        }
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
            "save" | "verify_save" | "test" => {
                if use_saved_secret {
                    let previous=sql_query("SELECT * FROM mymedia.services WHERE provider=$1 AND endpoint=$2 AND username=$3")
                        .bind::<Text,_>(&r.provider).bind::<Text,_>(&r.endpoint).bind::<Text,_>(&r.username).load::<Row>(&mut c).await.map_err(offline)?;
                    if let Some(row) = previous.into_iter().next() {
                        r.secret = row.secret;
                    }
                }
                drop(c);
                let verify =
                    r.action != "save" || matches!(r.provider.as_str(), "qbittorrent" | "redis");
                if verify {
                    result = probe(&r).await?;
                }
                if r.action != "test" {
                    let mut c = db::connection(pool).await?;
                    sql_query("INSERT INTO mymedia.services(provider,endpoint,username,secret) VALUES($1,$2,$3,$4)
                        ON CONFLICT(provider) DO UPDATE SET endpoint=excluded.endpoint,username=excluded.username,secret=excluded.secret")
                    .bind::<Text,_>(r.provider).bind::<Text,_>(r.endpoint).bind::<Text,_>(r.username).bind::<Text,_>(r.secret)
                    .execute(&mut c).await.map_err(offline)?;
                    result = if verify {
                        format!("{result}，配置已保存")
                    } else {
                        "配置已保存".into()
                    };
                }
            }
            _ => return Err(invalid("未知操作")),
        }
    }
    let mut c = db::connection(pool).await?;
    let mut services:Vec<_>=sql_query("SELECT provider,endpoint,username,CASE WHEN secret='' THEN '' ELSE '*' END AS secret FROM mymedia.services ORDER BY provider")
        .load::<Row>(&mut c).await.map_err(offline)?.into_iter().map(|r|ServiceConfig{provider:r.provider,endpoint:r.endpoint,username:r.username,has_secret:!r.secret.is_empty(),..Default::default()}).collect();
    for service in managed_services() {
        services.retain(|v| v.provider != service.provider);
        services.push(service);
    }
    Ok(ServicesResponse {
        services,
        result,
        ..Default::default()
    })
}
