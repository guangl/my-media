use crate::infrastructure::db::{Result, invalid};
use metadata_providers::api::{Backend, Endpoint, Validate};
use metadata_providers::providers::media::MediaProvider;
use reqwest::Client;
use std::sync::LazyLock;

pub(crate) fn metadata_endpoint() -> Result<Option<&'static Endpoint>> {
    static CONFIG: LazyLock<std::result::Result<Option<Endpoint>, String>> = LazyLock::new(|| {
        let address = std::env::var("MYMEDIA_METADATA_URL").unwrap_or_default();
        if address.trim().is_empty() {
            return Ok(None);
        }
        let token = std::env::var("MYMEDIA_METADATA_TOKEN").unwrap_or_default();
        Endpoint::new(address.trim(), &token).map(Some)
    });
    CONFIG.as_ref().map(Option::as_ref).map_err(|e| invalid(e))
}

pub(super) async fn probe(provider: MediaProvider, client: &Client) -> Result<String> {
    if let Some(endpoint) = metadata_endpoint()? {
        Backend::Remote(endpoint.clone())
            .validate(Validate { provider })
            .await
            .map_err(|_| invalid("元数据服务验证失败，请检查服务连接与来源凭据"))?;
    } else {
        provider
            .verify(client, &provider.managed_key().unwrap_or_default())
            .await
            .map_err(|reason| invalid(&reason))?;
    }
    Ok("接口验证成功".into())
}
