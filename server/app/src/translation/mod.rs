//! HTTP connection shared by metadata and subtitle translation jobs.
pub(crate) use failure::Failure;
use mymedia_core::translation::{Reply, Request};
use reqwest::{Client, RequestBuilder, Url};
use serde::de::DeserializeOwned;
use std::{env, time::Duration};

mod failure;
#[cfg(test)]
mod tests;

pub(crate) struct Endpoint {
    url: Url,
    token: String,
}

fn setting(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

impl Endpoint {
    pub(crate) fn shared() -> Option<Self> {
        Self::try_shared().ok()
    }

    pub(crate) fn try_shared() -> Result<Self, &'static str> {
        let base = setting("MYMEDIA_TRANSLATION_URL")
            .ok_or("请为片屿设置翻译服务根地址 MYMEDIA_TRANSLATION_URL 并重启")?;
        let token = setting("MYMEDIA_TRANSLATION_TOKEN")
            .ok_or("请为片屿设置与翻译服务一致的 MYMEDIA_TRANSLATION_TOKEN 并重启")?;
        Self::from_base(&base, token)
    }

    fn from_base(base: &str, token: String) -> Result<Self, &'static str> {
        let mut endpoint = Self::new(base.trim_end_matches('/'), token)?;
        if endpoint.url.query().is_some() {
            return Err("请从 MYMEDIA_TRANSLATION_URL 中移除查询参数并重启片屿");
        }
        endpoint
            .url
            .path_segments_mut()
            .map_err(|_| "翻译地址缺少有效路径。请检查 MYMEDIA_TRANSLATION_URL")?
            .pop_if_empty()
            .push("translate");
        Ok(endpoint)
    }

    pub(crate) fn metadata() -> Option<Self> {
        let url = setting("MYMEDIA_METADATA_TRANSLATION_URL");
        let token = setting("MYMEDIA_METADATA_TRANSLATION_TOKEN");
        if url.is_none()
            && token.is_none()
            && setting("MYMEDIA_TRANSLATION_URL").is_none()
            && setting("MYMEDIA_TRANSLATION_TOKEN").is_none()
        {
            // No external service is a normal, supported configuration.
            return None;
        }
        Self::metadata_override(url, token, Self::try_shared)
            .inspect_err(|message| tracing::warn!(reason = *message, "元数据翻译未启用，保留原文"))
            .ok()
    }

    // Legacy metadata configuration supplies a complete URL. Never mix credentials
    // or fall back to the shared service when only half of the pair is configured.
    fn metadata_override(
        url: Option<String>,
        token: Option<String>,
        shared: impl FnOnce() -> Result<Self, &'static str>,
    ) -> Result<Self, &'static str> {
        match (url, token) {
            (Some(url), Some(token)) => Self::new(&url, token),
            (None, None) => shared(),
            _ => Err(
                "请同时设置 MYMEDIA_METADATA_TRANSLATION_URL 和 MYMEDIA_METADATA_TRANSLATION_TOKEN，或同时清空以使用共用服务",
            ),
        }
    }

    fn new(url: &str, token: String) -> Result<Self, &'static str> {
        let invalid =
            "翻译服务地址无效。请使用带主机名的 HTTP(S) 地址，移除用户名、密码和片段后重启片屿";
        let url = Url::parse(url).map_err(|_| invalid)?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return Err(invalid);
        }
        if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(
                "翻译服务令牌无效。请在两端设置相同的非空 ASCII 令牌，去除空白和控制字符后重启",
            );
        }
        Ok(Self { url, token })
    }

    pub(crate) fn cache_identity(&self) -> [&[u8]; 2] {
        [self.url.as_str().as_bytes(), self.token.as_bytes()]
    }

    fn post(&self, client: &Client, request: &Request) -> RequestBuilder {
        client
            .post(self.url.clone())
            .bearer_auth(&self.token)
            .timeout(Duration::from_secs(if request.subtitle { 85 } else { 35 }))
            .json(request)
    }

    pub(crate) async fn send<T: DeserializeOwned>(
        &self,
        client: &Client,
        request: &Request,
    ) -> Result<Reply<T>, Failure> {
        let mut response = self
            .post(client, request)
            .send()
            .await
            .map_err(Failure::transport)?;
        let status = response.status();
        let limit = if !status.is_success() {
            16 * 1024
        } else if request.subtitle {
            4 * 1024 * 1024
        } else {
            160_000
        };
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(Failure::transport)? {
            if bytes.len() + chunk.len() > limit {
                if !status.is_success() {
                    // The response might have included a retry veto.
                    let mut failure = Failure::http(status.as_u16(), &[]);
                    failure.retryable = false;
                    return Err(failure);
                }
                return Err(Failure::local(
                    "response_too_large",
                    "翻译服务响应过大。请检查接口地址与返回格式，或减少每批文本量后重试",
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            return Err(Failure::http(status.as_u16(), &bytes));
        }
        let result: Reply<T> = serde_json::from_slice(&bytes).map_err(|_| {
            Failure::local(
                "invalid_json",
                "翻译服务返回格式无效。请检查返回的 JSON 是否包含 translations 译文数组",
            )
        })?;
        if result.translations.len() != request.texts.len() {
            return Err(Failure::local(
                "unexpected_translation_count",
                "翻译服务返回的条数与原文不一致。请检查接口是否逐条返回译文，修正后重试",
            ));
        }
        Ok(result)
    }
}
