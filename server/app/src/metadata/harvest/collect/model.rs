// Adapted for MyMedia from guangl/collect-metadata 4552833 (Apache-2.0).
use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use super::MediaKind;
pub(crate) type Fields = BTreeMap<&'static str, Value>;

#[derive(Serialize)]
pub(super) struct Lookup<'a> {
    pub(super) schema_version: u32,
    pub(super) media_type: MediaKind,
    pub(super) query: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) work_id: Option<&'a str>,
    pub(super) fields: Fields,
    pub(super) field_sources: BTreeMap<&'static str, &'static str>,
    pub(super) sources: Vec<Source>,
}

#[derive(Clone, Serialize)]
pub(crate) struct Source {
    pub(crate) provider: &'static str,
    pub(crate) url: String,
    pub(crate) status: &'static str,
    pub(crate) note: Option<String>,
    pub(crate) fields: Fields,
    pub(crate) data: Value,
}
