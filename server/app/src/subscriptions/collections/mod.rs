//! The client selects members. Only the current library report supplies movie metadata.
use super::exchange;
use crate::{infrastructure::db::Database, library::catalog::collections};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use subscription_core::movie;

#[cfg(test)]
#[path = "../../../../tests/app/subscriptions/collections/tests.rs"]
mod tests;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    library_id: String,
    group_id: String,
    #[serde(default)]
    keys: BTreeSet<String>,
}

pub(crate) async fn handle(database: &Database, input: Request) -> Result<Value, &'static str> {
    let stale = "合集已变化，请刷新后重试";
    let report = {
        let mut conn = database.conn().await.map_err(|_| "媒体库未连接")?;
        collections::read(&mut conn, &input.library_id)
            .await
            .map_err(|_| stale)?
    };
    let group = report["groups"]
        .as_array()
        .ok_or(stale)?
        .iter()
        .find(|g| g["id"] == input.group_id && g["hidden"] == false)
        .ok_or(stale)?;
    let films = group["items"].as_array().ok_or(stale)?;
    let candidates: BTreeMap<_, _> = films
        .iter()
        .filter_map(|f| Some((f["key"].as_str()?.to_owned(), movie(f)?)))
        .collect();
    exchange("collection", json!({"movies":candidates,"keys":input.keys}))
        .await
        .filter(|reply| {
            reply["states"].is_object() && reply["failed"].is_array() && reply["added"].is_u64()
        })
        .ok_or("无法处理电影订阅，请检查主服务订阅配置")
}
