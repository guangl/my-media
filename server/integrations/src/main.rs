//! Stateless, fixed-operation adapters. Only deployment settings select upstreams.
//! qBittorrent session cookies belong to the calling controller.
use axum::{
    Router,
    http::{Method, StatusCode, header},
    routing::get,
};
use connectrpc::{ConnectError, RequestContext, Response, ServiceRequest, ServiceResult};
use mymedia::integrations::v1::{ExecuteRequest, ExecuteResponse, IntegrationsService};
use reqwest::{Client, Url, redirect::Policy};
use std::sync::Arc;
use std::{env, time::Duration};
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;

mod novels;

connectrpc::include_generated!();

#[cfg(test)]
#[path = "../tests/unit/routes.rs"]
mod tests;

const LIMIT: usize = 20 << 20;

fn setting(key: &str) -> String {
    env::var(key).unwrap_or_default()
}

fn safe_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn allowed(method: &Method, path: &str) -> bool {
    match (method.as_str(), path) {
        (
            "GET",
            "release"
            | "novel"
            | "protection/api/v2/torrents/info"
            | "xunlei/v1/device"
            | "xunlei/v1/directories",
        )
        | (
            "POST",
            "notify"
            | "webhook"
            | "translate"
            | "protection/api/v2/auth/login"
            | "xunlei/v1/directories"
            | "xunlei/v1/tasks"
            | "xunlei/v1/resources/resolve",
        ) => true,
        (verb, _) if path.starts_with("qb/api/v2/") => matches!(
            (verb, &path[10..]),
            (
                "GET",
                "app/version" | "torrents/info" | "torrents/files" | "transfer/info"
            ) | (
                "POST",
                "auth/login"
                    | "torrents/add"
                    | "torrents/start"
                    | "torrents/stop"
                    | "torrents/delete"
                    | "torrents/filePrio"
            )
        ),
        (verb, _) if path.starts_with("xunlei/v1/tasks/") => {
            let (id, action) = path[16..].split_once('/').unwrap_or((&path[16..], ""));
            safe_id(id)
                && matches!(
                    (verb, action),
                    ("GET" | "DELETE", "") | ("POST", "pause" | "resume")
                )
        }
        _ => false,
    }
}

fn target(name: &str, suffix: &str) -> Result<Url, StatusCode> {
    let bad = StatusCode::SERVICE_UNAVAILABLE;
    let mut url = Url::parse(setting(name).trim()).map_err(|_| bad)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(bad);
    }
    if !suffix.is_empty() {
        if url.query().is_some() {
            return Err(bad);
        }
        url.path_segments_mut()
            .expect("HTTP URLs have hierarchical paths")
            .pop_if_empty()
            .extend(suffix.split('/'));
    }
    Ok(url)
}

fn destination(kind: &str, suffix: &str) -> Result<Url, StatusCode> {
    match kind {
        "release" => target("MYMEDIA_RELEASE_URL", ""),
        "notify" => {
            let key = setting("MYMEDIA_APPRISE_KEY");
            if !safe_id(&key) {
                return Err(StatusCode::SERVICE_UNAVAILABLE);
            }
            target("MYMEDIA_APPRISE_URL", &format!("notify/{key}"))
        }
        "webhook" => target("WEBHOOK", ""),
        "translate" => target("MYMEDIA_METADATA_TRANSLATION_URL", ""),
        "qb" => target("QB_URL", suffix),
        "protection" => target("MYMEDIA_QBITTORRENT_URL", suffix),
        "xunlei" => target("XUNLEI_URL", suffix),
        _ => Err(StatusCode::NOT_FOUND),
    }
}

struct Adapter(Client, String);

#[allow(refining_impl_trait)]
impl IntegrationsService for Adapter {
    async fn execute(
        &self,
        ctx: RequestContext,
        input: ServiceRequest<'_, ExecuteRequest>,
    ) -> ServiceResult<ExecuteResponse> {
        let auth = ctx
            .header("authorization")
            .map(|v| v.as_bytes())
            .unwrap_or_default();
        if !bool::from(auth.ct_eq(self.1.as_bytes())) {
            return Err(ConnectError::unauthenticated("集成服务令牌无效"));
        }
        run(&self.0, ctx, input.to_owned_message())
            .await
            .map_err(|status| match status {
                StatusCode::NOT_FOUND | StatusCode::BAD_REQUEST => {
                    ConnectError::invalid_argument("不支持的集成操作")
                }
                _ => ConnectError::unavailable("集成服务暂不可用"),
            })
    }
}

async fn run(
    client: &Client,
    ctx: RequestContext,
    input: ExecuteRequest,
) -> Result<Response<ExecuteResponse>, StatusCode> {
    let method = Method::from_bytes(input.verb.as_bytes()).map_err(|_| StatusCode::BAD_REQUEST)?;
    let path = input.operation.as_str();
    let body = input.payload;
    if body.len() > LIMIT {
        return Err(StatusCode::BAD_REQUEST);
    }
    let (kind, suffix) = path.split_once('/').unwrap_or((path, ""));
    let unavailable = StatusCode::SERVICE_UNAVAILABLE;
    let upstream = StatusCode::BAD_GATEWAY;
    let qb = matches!(kind, "qb" | "protection");
    if !allowed(&method, path) {
        return Err(StatusCode::NOT_FOUND);
    }
    let query = input.query.as_str();
    let mut url = if kind == "novel" {
        novels::target(query, &setting("MYMEDIA_NOVEL_ORIGINS"))?
    } else {
        destination(kind, suffix)?
    };
    if kind != "novel" && !query.is_empty() {
        if !(qb && matches!(suffix, "api/v2/torrents/info" | "api/v2/torrents/files")
            || kind == "xunlei" && method == Method::DELETE && query == "delete_files=true")
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        url.set_query(Some(query));
    }
    let mut req = client.request(method, url);
    let login = qb && suffix == "api/v2/auth/login";
    if login {
        let (user, pass) = if kind == "qb" {
            ("QB_USER", "QB_PASSWORD")
        } else {
            (
                "MYMEDIA_QBITTORRENT_USERNAME",
                "MYMEDIA_QBITTORRENT_PASSWORD",
            )
        };
        let username = setting(user);
        if username.is_empty() {
            return Ok(Response::new(ExecuteResponse {
                status: 200,
                payload: b"Ok.".to_vec(),
                ..Default::default()
            }));
        }
        req = req.form(&[("username", username), ("password", setting(pass))]);
    } else {
        if !input.media_type.is_empty() {
            req = req.header(header::CONTENT_TYPE, input.media_type)
        }
        if qb && let Some(cookie) = ctx.header(header::COOKIE) {
            req = req.header(header::COOKIE, cookie)
        }
        if kind == "xunlei"
            && let Some(key) = ctx.header("idempotency-key")
        {
            req = req.header("idempotency-key", key)
        }
        if matches!(kind, "translate" | "xunlei") {
            let token = setting(if kind == "translate" {
                "MYMEDIA_METADATA_TRANSLATION_TOKEN"
            } else {
                "XUNLEI_API_KEY"
            });
            if token.is_empty() {
                return Err(unavailable);
            }
            req = req.bearer_auth(token);
        }
        if kind == "webhook" && !setting("WEBHOOK_AUTHORIZATION").is_empty() {
            req = req.header(header::AUTHORIZATION, setting("WEBHOOK_AUTHORIZATION"))
        }
        if !body.is_empty() {
            req = req.body(body)
        }
    }
    let mut res = req.send().await.map_err(|_| upstream)?;
    let mut data = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|_| upstream)? {
        if data.len() + chunk.len() > LIMIT {
            return Err(upstream);
        }
        data.extend_from_slice(&chunk);
    }
    let media_type = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let mut reply = Response::new(ExecuteResponse {
        status: res.status().as_u16().into(),
        payload: data,
        media_type,
        ..Default::default()
    })
    .with_header("cache-control", "no-store");
    if login {
        for value in res
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(session_cookie)
        {
            reply.headers.append(header::SET_COOKIE, value);
        }
    }
    Ok(reply)
}

fn session_cookie(cookie: &header::HeaderValue) -> Option<header::HeaderValue> {
    let pair = cookie.to_str().ok()?.split(';').next().unwrap_or_default();
    if !pair.starts_with("SID=") && !pair.starts_with("QBT_SID") {
        return None;
    }
    format!("{pair}; Path=/mymedia.integrations.v1.IntegrationsService/; HttpOnly")
        .parse()
        .ok()
}

fn valid_token(token: &str) -> bool {
    token.len() >= 16 && token.bytes().all(|b| b.is_ascii_graphic())
}

#[tokio::main]
async fn main() {
    let token = setting("MYMEDIA_INTEGRATIONS_TOKEN");
    assert!(valid_token(&token), "invalid integration token");
    let client = Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(90))
        .user_agent("MyMedia-Integrations/1")
        .build()
        .unwrap();
    let rpc = connectrpc::Router::new()
        .add_service(Arc::new(Adapter(client, format!("Bearer {token}"))))
        .with_route_limits(
            "/mymedia.integrations.v1.IntegrationsService/Execute",
            connectrpc::Limits::default()
                .with_max_request_body_size(32 << 20)
                .with_max_message_size(32 << 20),
        )
        .into_axum_service();
    let app = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route_service("/mymedia.integrations.v1.IntegrationsService/{method}", rpc);
    let bind = env::var("MYMEDIA_BIND").unwrap_or("127.0.0.1:8794".into());
    axum::serve(TcpListener::bind(bind).await.unwrap(), app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .unwrap();
}
