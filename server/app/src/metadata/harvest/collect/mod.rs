//! The host supplies credentials, cached ratings and the translation client.
use super::{CLIENT, backend, ratings};
use metadata_providers::{
    api::Backend,
    collect::LookupResponse,
    harvest::manual::{Host, Rating},
};

pub(super) mod localization;

pub(super) struct Library;

impl Host for Library {
    fn private_peer(&self) -> Result<Option<metadata_providers::api::Endpoint>, String> {
        crate::metadata::endpoint()
            .map(Some)
            .map_err(|_| "元数据服务不可用".into())
    }
    fn backend(&self) -> Result<Backend, String> {
        backend().map_err(|_| "无法读取来源配置".into())
    }
    async fn localize(&self, lookup: LookupResponse, targets: Vec<String>) -> LookupResponse {
        localization::LanguageSettings::new()
            .localize_lookup(&CLIENT, lookup, targets)
            .await
    }
    async fn rating(&self, id: &str) -> Option<Rating> {
        ratings::read(id).await
    }
}
