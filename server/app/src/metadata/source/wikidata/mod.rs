use super::{Source, collector::normalized_title, fail};
use crate::db::Result;
use crate::metadata::harvest::providers::media::{
    MediaKind,
    wikidata::{claim_values, matches_kind, publication_date, search_query},
};
use crate::providers::valid_id;
use serde_json::{Value, json};

fn languages(locale: &str) -> Vec<String> {
    let tag = locale.replace('_', "-").to_ascii_lowercase();
    let base = tag.split('-').next().unwrap_or_default();
    let mut order = vec![tag.clone()];
    if base == "zh" {
        let traditional =
            matches!(tag.as_str(), "zh-tw" | "zh-hk" | "zh-mo") || tag.starts_with("zh-hant");
        order.push(if traditional { "zh-hant" } else { "zh-hans" }.into());
    }
    for code in [base, "en", "mul", "zh", "ja"] {
        if !order.iter().any(|entry| entry == code) {
            order.push(code.to_owned());
        }
    }
    order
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
        })
    };
    let original = claim_values(item, "P1476")
        .find_map(|v| v["text"].as_str().filter(|s| !s.trim().is_empty()));
    let title = label("labels").or(original).ok_or_else(fail)?;
    let description = label("descriptions");
    let date = publication_date(item);
    let mut fields = json!({
        "title": title, "original": original, "summary": description,
        "date": date, "wikidata": id,
        "imdb": claim_values(item, "P345").find_map(Value::as_str)
    });
    // Generic zh labels may be simplified even in a traditional library.
    // Only an exact region or script label can bypass conversion.
    if order.iter().any(|tag| tag == "zh-hant")
        && order
            .iter()
            .take(2)
            .any(|tag| item["labels"][tag]["value"] == title)
    {
        fields["_titleLocale"] = json!(locale);
    }
    let article = &item["sitelinks"]["enwiki"];
    if item["id"] == id
        && article["site"] == "enwiki"
        && matches_kind(item, MediaKind::Movie)
        && let Some(year) = date.and_then(|d| d.get(..4))
        && needs_plot(description, year)
    {
        fields["_enwiki"] = article["title"].clone();
    }
    Ok(fields)
}

fn exact_movie(item: &Value, query: &str, year: &str) -> bool {
    let query = normalized_title(query);
    !query.is_empty()
        && matches_kind(item, MediaKind::Movie)
        && publication_date(item).and_then(|date| date.get(..4)) == Some(year)
        && item["labels"]
            .as_object()
            .into_iter()
            .flat_map(|v| v.values())
            .filter_map(|v| v["value"].as_str())
            .chain(claim_values(item, "P1476").filter_map(|v| v["text"].as_str()))
            .any(|name| normalized_title(name) == query)
}

impl Source {
    // Keep automatic matching independent of the untyped manual entity search.
    // A partial page or a missing entity cannot prove that a match is unique.
    pub(in crate::metadata) async fn wikidata_movie(
        &self,
        title: &str,
        year: &str,
    ) -> Result<Option<(String, Value)>> {
        if self.name != "wikidata"
            || self.kind != "movie"
            || title.trim().is_empty()
            || title.chars().count() > 160
            || title.contains(['/', '\\'])
            || title.chars().any(char::is_control)
            || year.len() != 4
            || !year
                .parse::<u16>()
                .is_ok_and(|n| (1870..=2199).contains(&n))
        {
            return Ok(None);
        }
        let query = search_query(MediaKind::Movie, title);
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
        if rows.is_empty() || rows.len() > 8 || hits.get("continue").is_some() {
            return Ok(None);
        }
        let ids = rows
            .iter()
            .map(|row| {
                row["title"]
                    .as_str()
                    .filter(|id| valid_id("wikidata", id))
                    .ok_or_else(fail)
            })
            .collect::<Result<Vec<_>>>()?;
        let details = self
            .shared(self.get("/w/api.php").query(&[
                ("format", "json"),
                ("action", "wbgetentities"),
                ("ids", &ids.join("|")),
                ("props", "labels|descriptions|claims|sitelinks"),
                ("sitefilter", "enwiki"),
                ("languages", &languages(&self.lang).join("|")),
            ]))
            .await?;
        let mut selected = None;
        for id in ids {
            let item = &details["entities"][id];
            if item["id"] != id || !item["claims"].is_object() || item.get("missing").is_some() {
                return Err(fail());
            }
            if exact_movie(item, title, year) {
                if selected.is_some() {
                    return Ok(None);
                }
                let mut data = fields(item, id, &self.lang)?;
                data["mediaType"] = json!("movie");
                selected = Some((id.to_owned(), data));
            }
        }
        Ok(selected)
    }
}

#[cfg(test)]
mod tests;
