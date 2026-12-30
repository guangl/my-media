//! Encode an adapter operation as Connect JSON. The logical request is never sent.
use crate::endpoint;
use base64::{Engine, engine::general_purpose::STANDARD};
use http::{HeaderMap, Method, Response, header};
use reqwest::{Url, blocking};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Read;

const RPC: &str = "/mymedia.integrations.v1.IntegrationsService/Execute";
pub const TIMEOUT: &str = "集成服务响应超时";

pub fn qb_session(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok()?.split(';').next())
        .find(|pair| {
            pair.split_once('=').is_some_and(|(name, value)| {
                !value.trim().is_empty() && (name == "SID" || name.starts_with("QBT_SID"))
            })
        })
}

fn transport(e: reqwest::Error) -> &'static str {
    if e.is_timeout() { TIMEOUT } else { BAD }
}

const BAD: &str = "集成服务响应无效";
const LIMIT: usize = 32 << 20;
type Result<T> = std::result::Result<T, &'static str>;

fn operation(
    url: &Url,
    method: &Method,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<(Url, HeaderMap, Value)> {
    let mut base = url.clone();
    base.set_query(None);
    base.set_path(RPC);
    let base = endpoint(base.as_str())?;
    let mut forward = HeaderMap::new();
    for key in ["authorization", "cookie", "idempotency-key"] {
        if let Some(h) = headers.get(key) {
            forward.insert(key, h.clone());
        }
    }
    forward.insert(
        "connect-protocol-version",
        http::HeaderValue::from_static("1"),
    );
    let media = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    Ok((
        base,
        forward,
        json!({"verb":method.as_str(),"operation":url.path().trim_start_matches('/'),"query":url.query().unwrap_or_default(),"mediaType":media,"payload":STANDARD.encode(body)}),
    ))
}

#[derive(Deserialize)]
struct Reply {
    status: u16,
    #[serde(default)]
    payload: String,
    #[serde(rename = "mediaType", default)]
    media_type: String,
}

fn decode(bytes: &[u8], headers: &HeaderMap) -> Result<Response<Vec<u8>>> {
    if bytes.len() > LIMIT {
        return Err(BAD);
    }
    let r: Reply = serde_json::from_slice(bytes).map_err(|_| BAD)?;
    let mut out = Response::builder().status(r.status);
    for cookie in headers.get_all(header::SET_COOKIE) {
        out = out.header(header::SET_COOKIE, cookie)
    }
    if !r.media_type.is_empty() {
        out = out.header(header::CONTENT_TYPE, r.media_type)
    }
    let data = STANDARD.decode(r.payload).map_err(|_| BAD)?;
    out.header(header::CONTENT_LENGTH, data.len())
        .body(data)
        .map_err(|_| BAD)
}

pub async fn send(request: reqwest::RequestBuilder) -> Result<reqwest::Response> {
    send_limited(request, LIMIT).await
}

async fn send_limited(request: reqwest::RequestBuilder, limit: usize) -> Result<reqwest::Response> {
    let (client, r) = request.build_split();
    let r = r.map_err(|_| BAD)?;
    let data = match r.body() {
        Some(b) => b.as_bytes().ok_or(BAD)?,
        None => &[],
    };
    let (url, headers, body) = operation(r.url(), r.method(), r.headers(), data)?;
    let mut req = client.post(url).headers(headers).json(&body);
    if let Some(t) = r.timeout() {
        req = req.timeout(*t)
    }
    let mut response = req.send().await.map_err(transport)?;
    if response.status() != http::StatusCode::OK {
        return Err(BAD);
    }
    let mut raw = Vec::new();
    while let Some(block) = response.chunk().await.map_err(transport)? {
        if raw.len() + block.len() > limit {
            return Err(BAD);
        }
        raw.extend_from_slice(&block)
    }
    Ok(decode(&raw, response.headers())?.into())
}

pub fn send_blocking(request: blocking::RequestBuilder) -> Result<blocking::Response> {
    let (client, r) = request.build_split();
    let mut r = r.map_err(|_| BAD)?;
    let mut data = r.body_mut().take();
    let data = match data.as_mut() {
        Some(b) => b.buffer().map_err(|_| BAD)?,
        None => &[],
    };
    let (url, headers, body) = operation(r.url(), r.method(), r.headers(), data)?;
    let mut req = client.post(url).headers(headers).json(&body);
    if let Some(t) = r.timeout() {
        req = req.timeout(*t)
    }
    let mut response = req.send().map_err(transport)?;
    if response.status() != http::StatusCode::OK {
        return Err(BAD);
    }
    let mut raw = Vec::new();
    response
        .by_ref()
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut raw)
        .map_err(|_| BAD)?;
    Ok(decode(&raw, response.headers())?.into())
}

#[cfg(test)]
#[path = "../../../tests/crates/peers/adapter/tests.rs"]
mod tests;
