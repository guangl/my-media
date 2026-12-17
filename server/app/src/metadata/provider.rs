use crate::db::{Result, invalid};
use reqwest::RequestBuilder;

/// TMDB v3 accepts API keys as query parameters and read tokens as Bearer credentials.
pub(crate) fn tmdb_auth(request: RequestBuilder, secret: &str) -> RequestBuilder {
    let secret = secret.trim();
    if secret.len() == 32 && secret.bytes().all(|b| b.is_ascii_hexdigit()) {
        request.query(&[("api_key", secret)])
    } else if secret.is_empty() {
        request
    } else {
        request.bearer_auth(secret)
    }
}

pub fn provider(s: &str) -> Result<()> {
    if matches!(s, "local" | "tmdb" | "bangumi" | "tvmaze" | "wikidata") {
        Ok(())
    } else {
        Err(invalid("来源无效"))
    }
}

pub fn valid_id(name: &str, id: &str) -> bool {
    let Some(digits) = (if name == "wikidata" {
        id.strip_prefix('Q')
    } else {
        Some(id)
    }) else {
        return false;
    };
    digits.bytes().all(|b| b.is_ascii_digit()) && digits.parse::<u64>().is_ok_and(|n| n > 0)
}

pub(crate) fn valid_person(id: &str) -> bool {
    !id.starts_with('0') && valid_id("tmdb", id)
}
