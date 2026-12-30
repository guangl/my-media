//! Environment-managed connections. Callers can list and test, never change credentials.
use crate::infrastructure::db::{Result, invalid};
use crate::mymedia::v1::{ServicesRequest, ServicesResponse};
use connectrpc::ConnectError;
pub(crate) use managed::managed_services;
pub(crate) use metadata::{metadata_configured, metadata_endpoint};
use metadata_providers::api::configured_provider;
use reqwest::Client;
use std::time::Duration;
pub(crate) use torrents::{downloads, torrents};
pub(crate) use valkey::valkey_connection;

mod managed;
mod metadata;
#[cfg(test)]
#[path = "../../../../tests/app/infrastructure/services/tests.rs"]
mod tests;
mod torrents;
mod valkey;

pub(crate) fn can_probe(name: &str) -> bool {
    matches!(name, torrents::NAME | valkey::NAME) || configured_provider(name).is_some()
}

pub(crate) async fn probe(name: &str) -> Result<String> {
    if name == valkey::NAME {
        return valkey::verify().await;
    }
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("MyMedia/0.1")
        .cookie_store(true)
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| invalid("无法创建服务连接"))?;
    if name == torrents::NAME {
        return torrents::probe(&client).await;
    }
    let source = configured_provider(name).ok_or_else(|| invalid("该服务不支持连接测试"))?;
    tokio::time::timeout(Duration::from_secs(5), metadata::probe(source))
        .await
        .map_err(|_| ConnectError::deadline_exceeded("第三方服务响应超时"))?
}

pub(crate) async fn handle(r: ServicesRequest) -> Result<ServicesResponse> {
    let result = match r.action.as_str() {
        "list" => String::new(),
        "test" => probe(&r.provider).await?,
        valkey::NAME => format!("Valkey · {}", valkey::probe().await?),
        _ => return Err(invalid("外部服务仅通过环境变量配置")),
    };
    Ok(ServicesResponse {
        services: managed_services().collect(),
        result,
        ..Default::default()
    })
}
