//! Unary Connect transport for the independently deployed media services.
use buffa::Message;
use reqwest::{Client, StatusCode, Url, redirect::Policy};
use std::{sync::LazyLock, time::Duration};

include!(concat!(env!("OUT_DIR"), "/_services.rs"));

const LIMIT: usize = 16 * 1024 * 1024;
const FAILED: &str = "子服务未返回可用结果";
static CLIENT: LazyLock<reqwest::Result<Client>> = LazyLock::new(|| {
    Client::builder()
        .redirect(Policy::none())
        .no_proxy()
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(30))
        .build()
});

/// Pure operations may run in the local core on transport failure only.
/// A malformed response, refusal or invalid URL must never bypass validation.
pub(crate) async fn compute<Q: Message, R: Message>(
    base: &str,
    method: &str,
    input: &Q,
) -> Result<Option<R>, &'static str> {
    call_with(base, method, input, "", Duration::from_secs(30))
        .await
        .map_err(|_| FAILED)
}

type Failure = (StatusCode, String);

fn unavailable() -> Failure {
    (StatusCode::SERVICE_UNAVAILABLE, FAILED.to_owned())
}

pub(crate) async fn call_with<Q: Message, R: Message>(
    base: &str,
    method: &str,
    input: &Q,
    token: &str,
    timeout: Duration,
) -> Result<Option<R>, Failure> {
    let url = method_url(base, method)
        .map_err(|reason| (StatusCode::SERVICE_UNAVAILABLE, reason.into()))?;
    let url = mymedia_peers::endpoint(url.as_str()).map_err(|_| unavailable())?;
    let mut request = CLIENT
        .as_ref()
        .map_err(|_| unavailable())?
        .post(url)
        .timeout(timeout)
        .header("connect-protocol-version", "1")
        .header("content-type", "application/proto");
    if !token.is_empty() {
        request = request.bearer_auth(token);
    }
    let mut response = match request.body(input.encode_to_vec()).send().await {
        Ok(response) => response,
        Err(error) if error.is_connect() || error.is_timeout() => {
            tracing::warn!(method, "子服务连接失败或超时");
            return Ok(None);
        }
        Err(_) => return Err(unavailable()),
    };
    let status = response.status();
    if matches!(
        status,
        StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE | StatusCode::GATEWAY_TIMEOUT
    ) {
        tracing::warn!(method, %status, "子服务暂不可用");
        return Ok(None);
    }
    let valid_type = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| {
            s.split(';').next()
                == Some(if status.is_success() {
                    "application/proto"
                } else {
                    "application/json"
                })
        });
    if !valid_type || status.is_redirection() {
        return Err(unavailable());
    }
    let limit = if status.is_success() {
        LIMIT
    } else {
        16 * 1024
    };
    let mut bytes = Vec::new();
    loop {
        let chunk = match response.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(error) if status.is_success() && error.is_timeout() => {
                tracing::warn!(method, "读取子服务结果超时");
                return Ok(None);
            }
            Err(_) => return Err(unavailable()),
        };
        if bytes.len() + chunk.len() > limit {
            return Err(unavailable());
        }
        bytes.extend_from_slice(&chunk);
    }
    if !status.is_success() {
        let error: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| unavailable())?;
        let message = error["message"]
            .as_str()
            .filter(|m| {
                !m.is_empty() && m.len() <= 2048 && (token.is_empty() || !m.contains(token))
            })
            .unwrap_or(FAILED);
        return Err((status, message.into()));
    }
    R::decode_from_slice(&bytes)
        .map(Some)
        .map_err(|_| unavailable())
}

fn method_url(base: &str, method: &str) -> Result<Url, &'static str> {
    let invalid = "子服务地址无效";
    let mut url = Url::parse(base.trim_end_matches('/')).map_err(|_| invalid)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid);
    }
    url.path_segments_mut()
        .map_err(|_| invalid)?
        .pop_if_empty()
        .extend(method.trim_start_matches('/').split('/'));
    Ok(url)
}

#[cfg(test)]
#[path = "../../../../tests/app/infrastructure/rpc/tests.rs"]
mod tests;
