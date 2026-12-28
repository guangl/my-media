use crate::db::{Result, invalid};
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

pub(crate) fn valid_artwork(size: &str, name: &str) -> bool {
    matches!(size, "w342" | "w500" | "w780" | "w1280" | "original")
        && name.len() <= 128
        && name.rsplit_once('.').is_some_and(|(stem, ext)| {
            matches!(ext, "jpg" | "png" | "webp")
                && !stem.is_empty()
                && stem
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
}

#[cfg(test)]
mod tests;
