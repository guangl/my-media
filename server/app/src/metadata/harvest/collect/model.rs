// Adapted for MyMedia from guangl/collect-metadata 4552833 (Apache-2.0).
use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use super::LookupResponse;
use crate::metadata::harvest::providers::media::MediaKind;

pub(crate) type Fields = BTreeMap<&'static str, Value>;

#[derive(Serialize)]
struct Lookup<'a> {
    schema_version: u32,
    media_type: MediaKind,
    query: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    work_id: Option<&'a str>,
    fields: Fields,
    field_sources: BTreeMap<&'static str, &'static str>,
    sources: Vec<Source>,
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

pub(in crate::metadata::harvest) fn make_lookup(
    media_type: MediaKind,
    query: &str,
    work_id: Option<&str>,
    sources: Vec<Source>,
) -> Result<LookupResponse, String> {
    let mut fields = Fields::new();
    let mut field_sources = BTreeMap::new();
    for source in &sources {
        for (&key, value) in &source.fields {
            fields.entry(key).or_insert_with(|| value.clone());
            field_sources.entry(key).or_insert(source.provider);
        }
    }

    let record = serde_json::to_value(Lookup {
        schema_version: 2,
        media_type,
        query,
        work_id,
        fields,
        field_sources,
        sources,
    })
    .map_err(|error| error.to_string())?;
    Ok(LookupResponse { record })
}
