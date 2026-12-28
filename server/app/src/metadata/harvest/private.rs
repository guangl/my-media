//! Private lookups always use the in-process library. Only this adapter writes covers.
use super::{CAST_FIELDS, CLIENT};
use crate::{
    infrastructure::db::{Result, invalid},
    library::poster,
};
use metadata_providers::av;
pub(crate) use metadata_providers::av::filename::{
    private_flat_number, private_number_matches, private_organized_stem,
};

use serde_json::Value;
use std::path::Path;

struct Library<'a> {
    claim: &'a str,
}

impl av::Library for Library<'_> {
    fn patch(&self, record: &Value) -> Value {
        metadata_providers::harvest::patch(record, "", "", &CAST_FIELDS)
    }

    async fn cover_info(&self, url: &str) -> (usize, usize, bool) {
        let (w, h) = poster::cover_size(url).await;
        (w, h, poster::is_poster(url))
    }

    async fn import_cover(&self, bytes: Vec<u8>) -> Option<String> {
        poster::import_cover(bytes, self.claim).await
    }
}

pub(in crate::metadata) async fn private_movie(
    path: &str,
    claim: &str,
    old: &Value,
    language: &str,
) -> Result<Option<(String, String, Value)>> {
    av::private_movie(&CLIENT, &Library { claim }, Path::new(path), old, language)
        .await
        .map_err(invalid)
}
