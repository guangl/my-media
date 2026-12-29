//! MyMedia acquisition controller. The application owns the only live state and writer.
pub use anime::AnimeGuide;
#[cfg(test)]
use mymedia_subscriptions::support;
use mymedia_subscriptions::{catalog, network, releases};
pub use scheduler::{Offer, Round};
use serde_json::Value;
use state::write_json;
pub use state::{Acquisition, DeliveryIndex};
use uuid::Uuid;

#[cfg(not(test))]
use std::env::var as config;
#[cfg(test)]
use support::config;

#[cfg(test)]
use compat::main;
#[cfg(test)]
#[path = "../tests/unit/compat.rs"]
mod compat;

mod anime;
mod archive;
mod collection;
mod commands;
mod delivery;
mod downloads;
mod feeds;
mod gateways;
mod migration;
mod model;
mod notifications;
mod people;
mod playback;
#[cfg(test)]
#[path = "../tests/unit/preview/mod.rs"]
mod preview;
mod quality;
mod recovery;
mod removal;
mod scheduler;
mod season_packs;
mod snapshot;
mod state;

#[cfg(test)]
#[path = "../tests/unit/tests.rs"]
mod tests;
mod xunlei;

type Result<T> = std::result::Result<T, &'static str>;

fn var(key: &str) -> String {
    config(key).unwrap_or_default()
}
fn id() -> String {
    Uuid::new_v4().simple().to_string()
}
fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn num(v: &Value) -> i64 {
    v.as_i64()
        .unwrap_or_else(|| v.as_f64().unwrap_or_default() as i64)
}
fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn entries(v: &Value) -> impl Iterator<Item = (&String, &Value)> {
    v.as_object().into_iter().flatten()
}
fn remove(v: &mut Value, k: &str) {
    if let Some(map) = v.as_object_mut() {
        map.remove(k);
    }
}
fn project(v: &Value, fields: &[&str]) -> Value {
    Value::Object(
        entries(v)
            .filter(|(k, _)| fields.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    )
}
fn merge(v: &mut Value, fields: Value) {
    for (k, x) in entries(&fields) {
        v[k] = x.clone();
    }
}
fn search(state: &Value, show: &mut Value) -> Result<Vec<Value>> {
    if show["kind"] == "av" {
        delivery::root("av")?;
    }
    releases::search(crate::gateways::sources(), &snapshot::av_mode(state), show)
}
