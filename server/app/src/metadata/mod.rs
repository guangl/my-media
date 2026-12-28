use crate::db::TextRow;
use crate::db::{self, Result, invalid, offline};
use crate::mymedia::v1::{CandidatesRequest, CandidatesResponse};
use diesel::sql_query;
use diesel::sql_types::Text;
use diesel_async::RunQueryDsl;
use metadata_providers::api::Endpoint;
pub(crate) use refresh::prepare;
pub use refresh::worker;
pub(crate) use refresh::{bangumi_hint, plausible_translation, tmdb_hint};
use regex::Regex;
use serde_json::Value;
use source::Source;
use std::sync::LazyLock;

pub(crate) mod artwork;
pub(crate) mod characters;
pub(crate) mod harvest;
pub(crate) mod mapping_sync;
pub(crate) mod people;
mod refresh;
mod reuse;
mod source;

fn endpoint() -> Result<Option<&'static Endpoint>> {
    static CONFIG: LazyLock<std::result::Result<Option<Endpoint>, String>> = LazyLock::new(|| {
        let address = std::env::var("MYMEDIA_METADATA_URL").unwrap_or_default();
        if address.trim().is_empty() {
            return Ok(None);
        }
        let token = std::env::var("MYMEDIA_METADATA_TOKEN").unwrap_or_default();
        Endpoint::new(address.trim(), &token).map(Some)
    });
    CONFIG.as_ref().map(Option::as_ref).map_err(|e| invalid(e))
}

fn string(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().into(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

// Bangumi descriptions and TMDB fallback text can be untagged. Only promote
// Han text without kana or Hangul when the library requests Chinese.
fn without_readings(value: &str) -> std::borrow::Cow<'_, str> {
    static READINGS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[（(][^()（）]{0,80}[ぁ-ヺ][^()（）]{0,80}[）)]").unwrap());
    READINGS.replace_all(value, "")
}

fn japanese(value: &str) -> bool {
    value
        .chars()
        .any(|c| matches!(c,'ぁ'..='ゖ'|'ァ'..='ヺ'|'ｦ'..='ﾟ'))
}

fn foreign_script(value: &str) -> bool {
    let value = without_readings(value);

    // A translated Chinese sentence may preserve a katakana proper name.
    let mut han = 0;
    let mut katakana = 0;
    for c in value.chars() {
        match c {
            'ぁ'..='ゖ' | '가'..='힣' => return true,
            'ァ'..='ヺ' | 'ｦ'..='ﾟ' => katakana += 1,
            '㐀'..='鿿' => han += 1,
            _ => (),
        }
    }
    katakana > 0 && katakana * 2 > han
}
fn chinese_text(value: &str) -> bool {
    let value = without_readings(value);
    let mut han = false;
    for c in value.chars() {
        match c {
            'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ｦ'..='ﾟ' | '가'..='힣' => return false,
            '㐀'..='鿿' => han = true,
            _ => {}
        }
    }
    han
}

// The translation marker is internal to a collection pass, never a catalog field.
fn chinese_field(fields: &Value, key: &str) -> bool {
    let text = string(&fields[key]);
    (fields["_zh"][key] == true && tagged_chinese(&text)) || chinese_text(&text)
}

fn tagged_chinese(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '㐀'..='鿿')) && !foreign_script(text)
}

fn localized_field(language: &str, key: &str) -> bool {
    (language == "zh" || language.starts_with("zh-"))
        && matches!(key, "title" | "summary" | "episodeTitle" | "episodeSummary")
}

fn kind(category: &str, season: &str, requested: &str) -> String {
    if matches!(requested, "movie" | "tv") {
        return requested.into();
    }
    if category == "movie" || category == "documentary" && season.is_empty() {
        "movie".into()
    } else {
        "tv".into()
    }
}

pub async fn search(pool: &db::Db, r: CandidatesRequest) -> Result<CandidatesResponse> {
    if r.title.trim().is_empty()
        || r.title.len() > 256
        || (!r.year.is_empty() && (r.year.len() != 4 || r.year.parse::<u16>().is_err()))
    {
        return Err(invalid("请输入名称及可选的四位年份"));
    }
    let row = sql_query(
        "SELECT json_build_array(language,kind,provider)::text AS data
         FROM mymedia.library WHERE id=$1::uuid",
    )
    .bind::<Text, _>(r.library_id)
    .get_result::<TextRow>(&mut db::connection(pool).await?)
    .await
    .map_err(offline)?;
    let [lang, category, provider]: [String; 3] =
        serde_json::from_str(&row.data).map_err(offline)?;
    let src = Source::load(pool, &r.provider, &lang, kind(&category, "", &r.media_type)).await?;
    Ok(CandidatesResponse {
        matches: src
            .lookup(
                pool,
                r.title.trim(),
                &r.year,
                category == "series" && provider != "av",
            )
            .await?,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests;
