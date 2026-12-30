//! Connect clients for translation jobs. Custom JSON requests go through the integration service.
pub(crate) use failure::Failure;
use reqwest::{Client, RequestBuilder, Response, StatusCode, Url, header::CONTENT_TYPE};
use serde::de::DeserializeOwned;
use standby::Standby;
use std::{env, time::Duration};
pub(crate) use wire::{Context, Reply, Request};

mod custom;
mod failure;
mod standby;
#[cfg(test)]
#[path = "../../../../tests/app/infrastructure/translation_client/tests.rs"]
mod tests;
mod wire;

#[derive(Clone, Copy)]
enum Protocol {
    Connect,
    CustomJson,
}

pub(crate) struct Endpoint {
    protocol: Protocol,
    url: Url,
    token: String,
    standby: Option<Standby>,
}

fn setting(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

pub(crate) fn translation_retries() -> Option<u32> {
    setting("MYMEDIA_TRANSLATION_RETRIES")?.parse().ok()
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
        let mut endpoint = Self::new(Protocol::Connect, base.trim_end_matches('/'), token)?;
        if endpoint.url.query().is_some() {
            return Err("请从 MYMEDIA_TRANSLATION_URL 中移除查询参数并重启片屿");
        }
        endpoint
            .url
            .path_segments_mut()
            .map_err(|_| "翻译地址缺少有效路径。请检查 MYMEDIA_TRANSLATION_URL")?
            .pop_if_empty()
            .push("mymedia.translation.v1.TranslationService")
            .push("Translate");
        Ok(endpoint)
    }

    pub(crate) fn metadata() -> Option<Self> {
        Self::metadata_for(false)
    }

    pub(crate) fn metadata_for(public_automation: bool) -> Option<Self> {
        let (url, token) = if mymedia_peers::enabled("MYMEDIA_METADATA_TRANSLATION_ENABLED") {
            let (url, token) = mymedia_peers::integration("translate")
                .inspect_err(|reason| tracing::warn!(reason = *reason, "自定义翻译未启用"))
                .ok()?;
            (Some(url), Some(token))
        } else {
            (None, None)
        };
        if url.is_none()
            && token.is_none()
            && setting("MYMEDIA_TRANSLATION_URL").is_none()
            && setting("MYMEDIA_TRANSLATION_TOKEN").is_none()
        {
            // No external service is a normal, supported configuration.
            return None;
        }
        Self::metadata_override(url, token, || {
            Self::try_shared().map(|endpoint| endpoint.with_standby(public_automation))
        })
        .inspect_err(|message| tracing::warn!(reason = *message, "元数据翻译未启用，保留原文"))
        .ok()
    }

    // The adapter uses a separate JSON contract. Never mix credentials
    // or fall back to the shared service when only half of the pair is configured.
    fn metadata_override(
        url: Option<String>,
        token: Option<String>,
        shared: impl FnOnce() -> Result<Self, &'static str>,
    ) -> Result<Self, &'static str> {
        match (url, token) {
            (Some(url), Some(token)) => Self::new(Protocol::CustomJson, &url, token),
            (None, None) => shared(),
            _ => Err("请检查集成服务地址及令牌"),
        }
    }

    fn new(protocol: Protocol, url: &str, token: String) -> Result<Self, &'static str> {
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
        Ok(Self {
            protocol,
            url,
            token,
            standby: None,
        })
    }

    pub(crate) fn cache_identity(&self) -> [&[u8]; 4] {
        let backup = self.standby.as_ref().map(|s| s.endpoint.as_ref());
        [
            self.url.as_str().as_bytes(),
            self.token.as_bytes(),
            backup.map_or(&[], |e| e.url.as_str().as_bytes()),
            backup.map_or(&[], |e| e.token.as_bytes()),
        ]
    }

    fn post(&self, client: &Client, request: &Request, url: Url) -> RequestBuilder {
        let post = client
            .post(url)
            .bearer_auth(&self.token)
            .timeout(Duration::from_secs(if request.subtitle { 85 } else { 35 }));
        match self.protocol {
            Protocol::CustomJson => post.json(request),
            Protocol::Connect => post
                .header("connect-protocol-version", "1")
                .header("content-type", "application/proto")
                .body(request.encode()),
        }
    }

    async fn send_once<T: DeserializeOwned + From<String>>(
        &self,
        client: &Client,
        request: &Request,
    ) -> Result<Reply<T>, Failure> {
        let url =
            mymedia_peers::endpoint(self.url.as_str()).map_err(|e| Failure::local("address", e))?;
        let post = self.post(client, request, url);
        let mut response = match self.protocol {
            Protocol::Connect => post.send().await.map_err(Failure::transport)?,
            Protocol::CustomJson => mymedia_peers::adapter::send(post)
                .await
                .map_err(|e| Failure::local("integration", e))?,
        };
        let status = response.status();
        if matches!(self.protocol, Protocol::Connect)
            && status.is_success()
            && !protobuf_response(&response)
        {
            return Err(Failure::local(
                "invalid_protobuf",
                "翻译服务未返回 Protobuf 译文，请检查服务版本和代理配置",
            ));
        }
        let bytes = read_body(&mut response, request.subtitle).await?;
        if !status.is_success() {
            return Err(match self.protocol {
                Protocol::CustomJson => custom::failure(status.as_u16(), &bytes),
                Protocol::Connect => Failure::rpc(status.as_u16(), &bytes),
            });
        }
        match self.protocol {
            Protocol::CustomJson => custom::decode(&bytes, request),
            Protocol::Connect => Reply::decode_proto(&bytes, request),
        }
    }
}

fn protobuf_response(response: &Response) -> bool {
    response.status() == StatusCode::OK
        && response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/proto"))
}

async fn read_body(response: &mut Response, subtitle: bool) -> Result<Vec<u8>, Failure> {
    let status = response.status();
    let limit = if !status.is_success() {
        16 * 1024
    } else if subtitle {
        4 * 1024 * 1024
    } else {
        160_000
    };
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(Failure::transport)? {
        if bytes.len() + chunk.len() > limit {
            if !status.is_success() {
                // The response might have included a retry veto.
                return Err(Failure::service(
                    status.as_u16(),
                    "",
                    "",
                    None,
                    false,
                    false,
                ));
            }
            return Err(Failure::local(
                "response_too_large",
                "翻译服务响应过大。请检查接口地址与返回格式，或减少每批文本量后重试",
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
