use super::{Source, collector::normalized_title, fail};
use crate::db::Result;
use crate::media::{captions, language};
use crate::metadata::chinese_text;
use crate::providers::valid_id;
use metadata_providers::providers::media::{
    MediaKind,
    wikidata::{claim_values, matches_kind, publication_date, search_query},
};
use reqwest::RequestBuilder;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::sync::Arc;
use std::time::Duration;

mod series;

struct Results {
    ids: Vec<String>,
    details: Arc<Value>,
    locales: Option<Vec<String>>,
}

fn languages(locale: &str) -> Vec<String> {
    let tag = locale.replace('_', "-").to_ascii_lowercase();
    let base = tag.split('-').next().unwrap_or_default();
    let mut order = Vec::new();
    if tag != base {
        order.push(tag.clone());
    }
    if base == "zh" && !matches!(tag.as_str(), "zh-hant" | "zh-hans") {
        order.push(
            if language::traditional(locale) {
                "zh-hant"
            } else {
                "zh-hans"
            }
            .into(),
        );
    }
    for code in [base, "en", "mul", "zh", "ja"] {
        if !order.iter().any(|entry| entry == code) {
            order.push(code.to_owned());
        }
    }
    order
}

// Generic zh does not identify the script. Convert only the selected display
// text, never the original-title claim or the labels used for identification.
fn display<'a>((tag, text): (&str, &'a str), locale: &str) -> Cow<'a, str> {
    if tag == "zh" && language::chinese(locale) && chinese_text(text) {
        Cow::Owned(captions::localized(text, false, locale))
    } else {
        Cow::Borrowed(text)
    }
}

fn needs_plot(description: Option<&str>, year: &str) -> bool {
    let Some(text) = description else {
        return true;
    };
    let text = text.to_lowercase();
    text.chars().count() <= 100
        && text.contains(year)
        && !text.contains(['.', '!', '?', '。', '！', '？'])
        && ["film", "movie", "电影", "電影", "短片", "映画"]
            .iter()
            .any(|k| text.contains(k))
}

// Multiple active identifiers for one provider are ambiguous. Never pick by order.
fn linked_id<'a>(entity: &'a Value, property: &str, provider: &str) -> Option<&'a str> {
    let mut values = claim_values(entity, property);
    let id = values.next()?.as_str()?;
    (valid_id(provider, id) && !id.starts_with('0') && values.all(|v| v == id)).then_some(id)
}

pub(super) fn fields(item: &Value, id: &str, locale: &str) -> Result<Value> {
    if !item.is_object() || item.get("missing").is_some() || item.get("id").is_some_and(|v| v != id)
    {
        return Err(fail());
    }
    let order = languages(locale);
    let label = |key: &str| {
        order.iter().find_map(|lang| {
            item[key][lang]["value"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|text| (lang.as_str(), text))
        })
    };
    let original = claim_values(item, "P1476")
        .find_map(|v| v["text"].as_str().filter(|s| !s.trim().is_empty()));
    let title = label("labels")
        .or_else(|| original.map(|text| ("", text)))
        .ok_or_else(fail)?;
    let description = label("descriptions");
    let date = publication_date(item);
    let mut fields = json!({
        "title": display(title, locale), "original": original,
        "summary": description.map(|value| display(value,locale)),
        "date": date, "wikidata": id,
        "imdb": claim_values(item, "P345").find_map(Value::as_str)
    });
    // A converted generic label is not an official regional translation.
    if language::traditional(locale) && title.0.starts_with("zh-") {
        fields["_titleLocale"] = json!(locale);
    }
    if item["id"] == id && matches_kind(item, MediaKind::Movie) {
        fields["_movieLinks"] = json!({
            "tmdb": linked_id(item, "P4947", "tmdb"),
            "bangumi": linked_id(item, "P5732", "bangumi")
        });
        fields["_brief"] = json!(
            date.and_then(|d| d.get(..4))
                .is_some_and(|year| needs_plot(description.map(|(_, text)| text), year))
        );
    }
    let article = &item["sitelinks"]["enwiki"];
    if item["id"] == id
        && article["site"] == "enwiki"
        && matches_kind(item, MediaKind::Movie)
        && let Some(year) = date.and_then(|d| d.get(..4))
        && needs_plot(description.map(|(_, text)| text), year)
    {
        fields["_enwiki"] = article["title"].clone();
    }
    Ok(fields)
}

pub(super) fn identified(data: &Value, id: &str) -> bool {
    let item = &data["entities"][id];
    item["id"] == id && item["claims"].is_object() && item.get("missing").is_none()
}

fn exact_movie(item: &Value, query: &str, year: &str, locales: Option<&[String]>) -> bool {
    let query = normalized_title(query);
    !query.is_empty()
        && matches_kind(item, MediaKind::Movie)
        && publication_date(item).and_then(|date| date.get(..4)) == Some(year)
        && item["labels"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(lang, _)| locales.is_none_or(|allowed| allowed.contains(lang)))
            .filter_map(|(_, label)| label["value"].as_str())
            .chain(claim_values(item, "P1476").filter_map(|v| v["text"].as_str()))
            .any(|name| normalized_title(name) == query)
}

impl Source {
    pub(super) fn wikidata_entities(&self, ids: &str) -> RequestBuilder {
        self.get("/w/api.php").query(&[
            ("format", "json"),
            ("action", "wbgetentities"),
            ("ids", ids),
            ("props", "labels|descriptions|claims|sitelinks"),
            ("sitefilter", "enwiki"),
            ("languages", &languages(&self.lang).join("|")),
        ])
    }

    fn series_entities(&self, ids: &str) -> RequestBuilder {
        self.get("/w/api.php").query(&[
            ("format", "json"),
            ("action", "wbgetentities"),
            ("ids", ids),
            ("props", "labels|aliases|claims"),
            ("languages", "zh|zh-hans|zh-hant|zh-cn|zh-hk|zh-tw|en"),
        ])
    }

    // A partial page or missing entity cannot prove that a match is unique.
    async fn typed_results(&self, kind: MediaKind, title: &str) -> Result<Option<Results>> {
        if self.name != "wikidata"
            || title.trim().is_empty()
            || title.chars().count() > 160
            || title.contains(['/', '\\'])
            || title.chars().any(char::is_control)
        {
            return Ok(None);
        }
        let query = search_query(kind, title);
        let hits = self
            .shared(self.get("/w/api.php").query(&[
                ("format", "json"),
                ("action", "query"),
                ("list", "search"),
                ("srsearch", &query),
                ("srnamespace", "0"),
                ("srprop", ""),
                ("srlimit", "8"),
            ]))
            .await?;
        let rows = hits["query"]["search"].as_array().ok_or_else(fail)?;
        if rows.is_empty()
            || rows.len() > 8
            || hits.get("continue").is_some()
            || hits["query"]["searchinfo"]["totalhits"]
                .as_u64()
                .is_some_and(|n| n != rows.len() as u64)
        {
            return Ok(None);
        }
        let ids = rows
            .iter()
            .map(|row| {
                row["title"]
                    .as_str()
                    .filter(|id| valid_id("wikidata", id))
                    .map(str::to_owned)
                    .ok_or_else(fail)
            })
            .collect::<Result<Vec<_>>>()?;
        let complete = |data: &Value| ids.iter().all(|id| identified(data, id));
        let query = if kind == MediaKind::Series {
            self.series_entities(&ids.join("|"))
        } else {
            self.wikidata_entities(&ids.join("|"))
        };
        let (details, locales) = match self.shared_checked(query, &complete).await {
            // Do not fan out a failed batch or infer uniqueness from a subset.
            Err(error) if ids.len() == 1 && Self::transient(&error) => {
                let path = format!("/wiki/Special:EntityData/{}.json", ids[0]);
                let details = tokio::time::timeout(
                    Duration::from_secs(5),
                    self.shared_checked(self.get(&path), &complete),
                )
                .await
                .unwrap_or(Err(error))?;
                // The full entity includes unrelated translations that were
                // not requested from the primary API.
                (details, Some(languages(&self.lang)))
            }
            result => (result?, None),
        };
        Ok(Some(Results {
            ids,
            details,
            locales,
        }))
    }

    pub(in crate::metadata) async fn wikidata_movie(
        &self,
        title: &str,
        year: &str,
    ) -> Result<Option<(String, Value)>> {
        if self.kind != "movie"
            || year.len() != 4
            || !year
                .parse::<u16>()
                .is_ok_and(|n| (1870..=2199).contains(&n))
        {
            return Ok(None);
        }
        let Some(results) = self.typed_results(MediaKind::Movie, title).await? else {
            return Ok(None);
        };
        let mut selected = None;
        for id in results.ids {
            let item = &results.details["entities"][&id];
            if exact_movie(item, title, year, results.locales.as_deref()) {
                if selected.is_some() {
                    return Ok(None);
                }
                let mut data = fields(item, &id, &self.lang)?;
                data["mediaType"] = json!("movie");
                selected = Some((id, data));
            }
        }
        Ok(selected)
    }
}

#[cfg(test)]
mod tests;
