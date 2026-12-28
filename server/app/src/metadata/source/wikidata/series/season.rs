//! Follow an explicitly numbered, reciprocal series/season link to a Chinese article.
use super::{identifier, start_year};
use crate::metadata::source::{Source, wikidata::identified};
use crate::providers::valid_id;
use metadata_providers::providers::media::{
    MediaKind,
    wikidata::{claim_values, matches_kind},
};
use serde_json::Value;

pub(super) fn numbered_link<'a>(item: &'a Value, property: &str, number: u32) -> Option<&'a str> {
    let mut selected = None;
    for claim in item["claims"][property].as_array()? {
        let Some(numbers) = claim["qualifiers"]["P1545"].as_array() else {
            continue;
        };
        let ordinal = |n: &Value| n["datavalue"]["value"].as_str()?.parse::<u32>().ok();
        if claim["rank"] == "deprecated" || !numbers.iter().any(|n| ordinal(n) == Some(number)) {
            continue;
        }
        if numbers.len() != 1 || selected.is_some() {
            return None;
        }
        let id = claim["mainsnak"]["datavalue"]["value"]["id"].as_str()?;
        selected = Some(id);
    }
    selected.filter(|id| valid_id("wikidata", id))
}

pub(super) fn season_page(item: &Value, series: &str, season: u32) -> Option<String> {
    let page = &item["sitelinks"]["zhwiki"];
    if !claim_values(item, "P31").any(|v| v["id"] == "Q3464665")
        || numbered_link(item, "P179", season)? != series
        || claim_values(item, "P179").any(|v| v["id"] != series)
        || page["site"] != "zhwiki"
    {
        return None;
    }
    let title = page["title"].as_str()?.trim();
    (!title.is_empty()
        && title.len() <= 256
        && !title.contains(['/', '\\', '#', '|', ':', '<', '>'])
        && !title.chars().any(char::is_control))
    .then(|| title.to_owned())
}

impl Source {
    // An established TVmaze item may have been imported before Wikidata was
    // linked. Use only the public numeric ID; never send a path or local name.
    async fn series_id(&self, maze: &str) -> Option<String> {
        let hits = self
            .shared(self.get("/w/api.php").query(&[
                ("format", "json"),
                ("action", "query"),
                ("list", "search"),
                ("srsearch", &format!("haswbstatement:P8600={maze}")),
                ("srnamespace", "0"),
                ("srprop", ""),
                ("srlimit", "2"),
            ]))
            .await
            .ok()?;
        let [hit] = hits["query"]["search"].as_array()?.as_slice() else {
            return None;
        };
        if hits.get("continue").is_some()
            || hits["query"]["searchinfo"]["totalhits"]
                .as_u64()
                .is_some_and(|n| n != 1)
        {
            return None;
        }
        Some(hit["title"].as_str()?.to_owned())
    }

    async fn verified_series(&self, maze: &str, fields: &Value) -> Option<(String, Value)> {
        let imdb = fields["imdb"].as_str()?.strip_prefix("tt")?;
        if self.name != "wikidata" || !valid_id("tvmaze", maze) {
            return None;
        }
        if !(7..=12).contains(&imdb.len()) || !imdb.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let id = match fields["wikidata"].as_str() {
            Some(id) => id.to_owned(),
            None => self.series_id(maze).await?,
        };
        if !valid_id("wikidata", &id) {
            return None;
        }
        let details = self
            .shared_checked(self.series_entities(&id), &|data| identified(data, &id))
            .await
            .ok()?;
        let series = &details["entities"][&id];
        if !matches_kind(series, MediaKind::Series)
            || identifier(series, "P8600")? != maze
            || identifier(series, "P345")? != fields["imdb"].as_str()?
            || start_year(series)? != fields["date"].as_str()?.get(..4)?
        {
            return None;
        }
        let item = series.clone();
        Some((id, item))
    }

    pub(in crate::metadata) async fn series_title(
        &self,
        maze: &str,
        fields: &Value,
    ) -> Option<String> {
        let (id, item) = self.verified_series(maze, fields).await?;
        let data = super::super::fields(&item, &id, &self.lang).ok()?;
        let title = data["title"].as_str()?;
        crate::metadata::chinese_text(title).then(|| title.to_owned())
    }

    pub(in crate::metadata::source) async fn chinese_season(
        &self,
        maze: &str,
        fields: &Value,
        season: u32,
    ) -> Option<(String, String)> {
        if season == 0 {
            return None;
        }
        let (id, item) = self.verified_series(maze, fields).await?;
        let series = &item;
        let linked = numbered_link(series, "P527", season)?;
        let data = self
            .shared_checked(
                self.get("/w/api.php").query(&[
                    ("format", "json"),
                    ("action", "wbgetentities"),
                    ("ids", linked),
                    ("props", "claims|sitelinks"),
                    ("sitefilter", "zhwiki"),
                ]),
                &|data| identified(data, linked),
            )
            .await
            .ok()?;
        let page = season_page(&data["entities"][linked], &id, season)?;
        Some((linked.to_owned(), page))
    }
}
