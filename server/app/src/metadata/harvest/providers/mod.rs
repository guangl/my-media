// Adapted for MyMedia from guangl/collect-metadata 4552833 (Apache-2.0).
use reqwest::{Client, RequestBuilder, StatusCode, Url, header};
use scraper::ElementRef;
use serde_json::{Value, json};

use crate::metadata::harvest::{
    collect::{Fields, Source},
    diagnostics,
};
use crate::metadata::reuse;

pub(crate) mod av;
pub(crate) mod media;

#[derive(Clone)]
pub(crate) enum Failure {
    NotFound,
    Transient(String),
    Unavailable(String),
}

impl Failure {
    fn format_changed() -> Self {
        Self::Unavailable("页面格式变化，或来源要求登录。".into())
    }

    pub(crate) fn description(&self) -> &str {
        match self {
            Self::NotFound => "来源没有找到此条目。",
            Self::Transient(message) | Self::Unavailable(message) => message,
        }
    }
}

async fn request(client: &Client, url: &Url, accept: &str) -> Result<String, Failure> {
    request_text(url, |current| {
        client.get(current).header(header::ACCEPT, accept)
    })
    .await
}

async fn request_text(url: &Url, build: impl Fn(Url) -> RequestBuilder) -> Result<String, Failure> {
    // Compare the actual authenticated request, including search bodies. Keep
    // private lookups and non-JSON providers outside this shared cache.
    if matches!(
        url.path(),
        "/3/authentication" | "/v0/me" | "/v0/subjects/253"
    ) || !matches!(
        url.host_str(),
        Some("api.bgm.tv" | "api.themoviedb.org" | "api.tvmaze.com" | "www.wikidata.org")
    ) {
        return download_text(url, build).await;
    }
    let request = build(url.clone())
        .build()
        .map_err(|_| Failure::format_changed())?;
    let mut parts = vec![
        b"manual".as_slice(),
        request.method().as_str().as_bytes(),
        request.url().as_str().as_bytes(),
    ];
    for (name, value) in request.headers() {
        parts.extend([name.as_str().as_bytes(), value.as_bytes()]);
    }
    if let Some(body) = request.body() {
        let Some(bytes) = body.as_bytes() else {
            return download_text(url, build).await;
        };
        parts.push(bytes);
    }
    let key = reuse::digest(&parts);
    reuse::recent(key, async {
        match download_text(url, build).await {
            Err(Failure::NotFound) => Ok(None),
            other => other.map(Some),
        }
    })
    .await?
    .ok_or(Failure::NotFound)
}

async fn download_text(
    url: &Url,
    build: impl Fn(Url) -> RequestBuilder,
) -> Result<String, Failure> {
    let provider = match url.host_str() {
        Some("api.bgm.tv") => "Bangumi",
        Some("api.themoviedb.org") => "TMDB",
        Some("api.tvmaze.com") => "TVmaze",
        Some("www.wikidata.org") => "Wikidata",
        Some("r18.dev") => "R18.dev",
        Some("www.javdatabase.com") => "JAVDatabase",
        Some("javdb.com") => "JavDB",
        Some("s1s1s1.com") => "S1",
        _ => "metadata_source",
    };
    let unavailable = |error: reqwest::Error| {
        diagnostics::warn(
            "source_request_failed",
            json!({"provider": provider, "reason": diagnostics::http_reason(&error)}),
        );
        Failure::Transient(
            if error.is_timeout() {
                "请求超时。"
            } else {
                "无法连接来源。"
            }
            .into(),
        )
    };

    let mut current = url.clone();
    for _ in 0..4 {
        #[cfg(debug_assertions)]
        let target = if let Some(port) = super::fixture_port() {
            let mut local = Url::parse(&format!(
                "http://127.0.0.1:{port}/{provider}{}",
                current.path()
            ))
            .unwrap();
            local.set_query(current.query());
            local
        } else {
            current.clone()
        };
        #[cfg(not(debug_assertions))]
        let target = current.clone();
        let mut response = build(target).send().await.map_err(unavailable)?;
        let status = response.status();
        if status != StatusCode::NOT_FOUND && (status.is_client_error() || status.is_server_error())
        {
            diagnostics::warn(
                "source_request_failed",
                json!({"provider": provider, "status": status.as_u16()}),
            );
        }
        match status {
            StatusCode::NOT_FOUND => return Err(Failure::NotFound),
            StatusCode::UNAUTHORIZED if provider == "TMDB" => {
                return Err(Failure::Unavailable(
                    "TMDB 凭据无效或已过期（HTTP 401），请更新 API Key 或读取令牌。".into(),
                ));
            }
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                return Err(Failure::Unavailable(format!(
                    "来源限制访问（HTTP {status}）。"
                )));
            }
            StatusCode::TOO_MANY_REQUESTS => {
                return Err(Failure::Unavailable(
                    "来源限制请求频率（HTTP 429）。".into(),
                ));
            }
            _ if status.is_server_error()
                && !response.headers().contains_key(header::RETRY_AFTER) =>
            {
                return Err(Failure::Transient(format!("来源返回 HTTP {status}。")));
            }
            _ if status.is_redirection() => {
                current = response
                    .headers()
                    .get(header::LOCATION)
                    .and_then(|value| current.join(value.to_str().ok()?).ok())
                    .filter(|next| next.scheme() == "https" && next.host_str() == url.host_str())
                    .ok_or(Failure::format_changed())?;
            }
            _ if status.is_success() => {
                let limit = 4 * 1024 * 1024;
                let mut bytes = Vec::new();
                while let Some(chunk) = response.chunk().await.map_err(unavailable)? {
                    if bytes.len() + chunk.len() > limit {
                        return Err(Failure::Unavailable("来源响应超过大小限制。".into()));
                    }
                    bytes.extend_from_slice(&chunk);
                }
                return String::from_utf8(bytes)
                    .map_err(|_| Failure::Unavailable("来源返回了无效的 UTF-8。".into()));
            }
            _ => return Err(Failure::Unavailable(format!("来源返回 HTTP {status}。"))),
        }
    }
    Err(Failure::Unavailable("来源重定向次数过多。".into()))
}

impl Source {
    pub(crate) fn found(provider: &'static str, url: &Url, fields: Fields, data: Value) -> Self {
        Self {
            provider,
            url: url.to_string(),
            status: "ok",
            note: None,
            fields,
            data,
        }
    }

    fn failure(provider: &'static str, url: &Url, error: Failure) -> Self {
        if !matches!(error, Failure::NotFound) {
            diagnostics::warn("source_detail_unavailable", json!({"provider": provider}));
        }
        Self {
            provider,
            url: url.to_string(),
            status: match error {
                Failure::NotFound => "not_found",
                Failure::Transient(_) | Failure::Unavailable(_) => "unavailable",
            },
            note: Some(error.description().to_owned()),
            fields: Fields::new(),
            data: Value::Null,
        }
    }
}

pub(crate) fn field_map<const N: usize>(values: [(&'static str, Value); N]) -> Fields {
    values
        .into_iter()
        .filter(|(_, value)| match value {
            Value::Null => false,
            Value::String(text) => !text.trim().is_empty(),
            Value::Array(array) => !array.is_empty(),
            _ => true,
        })
        .collect()
}

fn text(node: ElementRef<'_>) -> String {
    node.text()
        .flat_map(|value| value.split_whitespace())
        .collect::<Vec<_>>()
        .join(" ")
}
