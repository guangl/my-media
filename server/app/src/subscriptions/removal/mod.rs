//! Bind source deletion to specific subscriptions, never to a title search.
use super::exchange;
use crate::{
    infrastructure::db::{Result, invalid},
    metadata,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, env, path::Path};

#[cfg(test)]
#[path = "../../../../tests/app/subscriptions/removal/tests.rs"]
mod tests;

#[derive(Default, Deserialize)]
pub(crate) struct Metadata {
    kind: String,
    provider: String,
    external_id: String,
    bangumi: String,
    tmdb: String,
}

pub(crate) struct Source<'a> {
    pub metadata: &'a Metadata,
    pub path: &'a Path,
    pub root: &'a Path,
    pub season: &'a str,
    pub episode: &'a str,
    pub fingerprint: &'a str,
}

#[derive(Deserialize, Serialize, PartialEq)]
pub(crate) struct Subscription {
    key: String,
    label: String,
    identity: Value,
}

impl Source<'_> {
    // The service needs only local identity hints and the delivery fingerprint.
    // Paths and media roots are never sent across the boundary.
    fn hints(&self) -> Value {
        let path = self.path.to_str().unwrap_or_default();
        let root = self.root.to_str().unwrap_or_default();
        let meta = self.metadata;
        subscription_core::removal_hints(
            json!({"kind":meta.kind,"provider":meta.provider,"external_id":meta.external_id,
            "season":self.season,"episode":self.episode,"tmdb":meta.tmdb,"bangumi":meta.bangumi}),
            self.fingerprint,
            metadata::tmdb_hint(path, root),
            metadata::bangumi_hint(path, root),
        )
    }
}

pub(crate) fn labels(rows: &[Subscription]) -> Vec<&str> {
    rows.iter().map(|row| row.label.as_str()).collect()
}

fn unavailable() -> connectrpc::ConnectError {
    invalid("无法核对关联订阅，请检查订阅服务或取消勾选“同时删除关联订阅”")
}

pub(crate) async fn preview(sources: &[Source<'_>]) -> Result<Vec<Subscription>> {
    if super::host::local().is_none()
        && env::var("MYMEDIA_SUBSCRIPTIONS_URL")
            .unwrap_or_default()
            .trim()
            .is_empty()
    {
        return Ok(Vec::new());
    }
    let sources = sources.iter().map(Source::hints).collect::<Vec<_>>();
    let mut result = exchange("previewDelete", json!({"sources":sources}))
        .await
        .ok_or_else(unavailable)?;
    if let Some(label) = result["busy"].as_str() {
        return Err(invalid(&format!(
            "{label} 仍有未结束的任务，请先处理任务或取消勾选“同时删除关联订阅”"
        )));
    }
    serde_json::from_value(result["subscriptions"].take()).map_err(|_| unavailable())
}

pub(crate) async fn execute(rows: &[Subscription]) -> Result<()> {
    // The subscription service compares these identities under the same lock
    // as the removal. Never expand the confirmed set after unlinking files.
    let expected: BTreeMap<_, _> = rows.iter().map(|row| (&row.key, &row.identity)).collect();
    if exchange("deleteConfirmed", json!({"expected":expected}))
        .await
        .is_some_and(|v| v["ok"] == true)
    {
        Ok(())
    } else {
        Err(invalid(
            "源文件已删除，无法确认关联订阅的删除结果，请在订阅页核对",
        ))
    }
}
