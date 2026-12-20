use super::{Source, fail, fetch, first, string, valid_id};
use crate::db::Result;
use crate::mymedia::v1::Candidate;
use chrono::NaiveDate;
use serde_json::{Value, json};
use std::time::Duration;

fn usable(title: &str) -> bool {
    let compact: String = title.chars().filter(|c| !c.is_whitespace()).collect();
    let lower = compact.to_ascii_lowercase();
    let number = lower
        .strip_prefix("episode")
        .or_else(|| lower.strip_prefix("ep"))
        .or_else(|| {
            lower
                .strip_prefix('第')
                .and_then(|s| s.strip_suffix(['集', '话', '話', '回']))
        })
        .unwrap_or(&lower);
    !compact.is_empty()
        && !number
            .chars()
            .all(|c| c.is_ascii_digit() || ('０'..='９').contains(&c))
}

// Choose each field independently. A translated title need not have a synopsis.
fn localized(data: &Value, key: &str, lang: &str, original: &str, episode: bool) -> String {
    let (language, region) = lang.split_once('-').unwrap_or((lang, ""));
    let accept = |s: &String| !s.is_empty() && (!episode || key != "name" || usable(s));
    let translation = |code: &str, country: Option<&str>| {
        data["translations"]["translations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|row| {
                !code.is_empty()
                    && row["iso_639_1"] == code
                    && country.is_none_or(|r| row["iso_3166_1"] == r)
            })
            .map(|row| string(&row["data"][key]))
            .find(accept)
    };
    translation(language, Some(region))
        .or_else(|| translation(language, None))
        .or_else(|| Some(string(&data[key])).filter(accept))
        .or_else(|| translation(original, None))
        .or_else(|| translation("en", None))
        .unwrap_or_default()
}

pub(super) fn tmdb_work(v: &Value, fields: &mut Value, language: &str, movie: bool) {
    let original = string(&v["original_language"]);
    for (key, field) in [
        (if movie { "title" } else { "name" }, "title"),
        ("overview", "summary"),
    ] {
        let text = localized(v, key, language, &original, false);
        if !text.is_empty() {
            fields[field] = json!(text);
        }
    }
    let mut aliases = Vec::new();
    let titles = &v["alternative_titles"][if movie { "titles" } else { "results" }];
    for row in titles.as_array().into_iter().flatten() {
        let title = string(&row["title"]);
        if !title.is_empty()
            && title.len() <= 256
            && fields["title"] != title
            && fields["original"] != title
            && !aliases.contains(&title)
        {
            aliases.push(title);
            if aliases.len() == 16 {
                break;
            }
        }
    }
    fields["aliases"] = json!(aliases.join("、"));
}

pub(super) fn tmdb_episode(ep: &Value, fields: &mut Value, language: &str) {
    let original = string(&fields["language"]);
    fields["episodeTitle"] = json!(localized(ep, "name", language, &original, true));
    fields["episodeSummary"] = json!(localized(ep, "overview", language, &original, true));
}

pub(super) fn number(ep: &Value, special: bool) -> Option<u64> {
    let n = ep["ep"]
        .as_f64()
        .filter(|n| !special && *n > 0.)
        .or_else(|| ep["sort"].as_f64())?;
    (n.fract() == 0. && (1.0..=65535.0).contains(&n)).then_some(n as u64)
}

fn verified(fields: &Value, ep: &Value, season: u32) -> bool {
    let air = string(&fields["episodeAirDate"]);
    let other = string(&ep["airdate"]);
    if !air.is_empty() && !other.is_empty() {
        return air == other && NaiveDate::parse_from_str(&air, "%Y-%m-%d").is_ok();
    }
    let title = string(&fields["episodeTitle"]);
    season == 1
        && usable(&title)
        && ["name", "name_cn"]
            .iter()
            .any(|key| string(&ep[key]) == title)
}

fn unique_match(hits: &[Candidate], title: &str, year: &str) -> Option<String> {
    let normalize = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let title = normalize(title);
    if title.is_empty() {
        return None;
    }
    let mut matches = hits.iter().filter(|hit| {
        (year.is_empty() || hit.year == year)
            && (normalize(&hit.title) == title || normalize(&hit.original) == title)
    });
    let first = matches.next()?;
    matches
        .all(|hit| hit.external_id == first.external_id)
        .then(|| first.external_id.clone())
}

impl Source {
    pub(in crate::metadata) async fn resolve(
        &self,
        existing: &str,
        title: &str,
        year: &str,
        anime: bool,
    ) -> Result<Option<String>> {
        if !existing.is_empty() {
            return Ok(Some(existing.to_owned()));
        }
        if self.name == "wikidata" {
            return Ok(None);
        }
        let hits = self.candidates(title, year, anime).await?;
        Ok(unique_match(&hits, title, year))
    }

    // Season-relative numbers may restart on a later page. Never infer a
    // page from an episode number or accept a partial catalogue as unique.
    pub(super) async fn visit_episodes(
        &self,
        id: &str,
        special: bool,
        mut visit: impl FnMut(u64, &Value) -> Result<()>,
    ) -> Result<()> {
        let kind = u8::from(special);
        for offset in (0..10000_u64).step_by(100) {
            let page = fetch(self.get(&format!(
                "/episodes?subject_id={id}&type={kind}&limit=100&offset={offset}"
            )))
            .await?;
            let data = page["data"].as_array().ok_or_else(fail)?;
            for ep in data {
                if ep.get("type").is_none_or(|t| *t == kind)
                    && ep.get("subject_id").is_none_or(|v| string(v) == id)
                    && let Some(index) = number(ep, special)
                {
                    visit(index, ep)?;
                }
            }
            let end = offset + data.len() as u64;
            if page["total"]
                .as_u64()
                .map_or(data.len() < 100, |total| end >= total)
            {
                return Ok(());
            }
            if data.len() != 100 {
                return Err(fail());
            }
        }
        Err(fail())
    }

    pub(super) async fn bangumi_episode(
        &self,
        id: &str,
        season: u32,
        episode: u32,
    ) -> Result<Value> {
        let mut hit = None;
        let scan = self.visit_episodes(id, season == 0, |index, ep| {
            if index == u64::from(episode) {
                if hit.is_some() {
                    return Err(fail());
                }
                hit = Some(ep.clone());
            }
            Ok(())
        });
        tokio::time::timeout(Duration::from_secs(24), scan)
            .await
            .map_err(|_| fail())??;
        hit.ok_or_else(fail)
    }

    pub(in crate::metadata) async fn supplement(
        &self,
        id: &str,
        season: &str,
        episode: &str,
        fields: &mut Value,
    ) -> Result<()> {
        if self.name != "bangumi" || !valid_id("bangumi", id) {
            return Err(fail());
        }
        let subject = fetch(self.get(&format!("/subjects/{id}"))).await?;
        if subject.get("id").is_some_and(|v| string(v) != id) {
            return Err(fail());
        }
        fields["bangumiScore"] = subject["rating"]["score"].clone();
        fields["bangumiVotes"] = subject["rating"]["total"].clone();
        if !matches!(self.lang.as_str(), "zh" | "zh-CN" | "zh-Hans") {
            return Ok(());
        }
        for (key, value) in [
            ("title", string(&subject["name_cn"])),
            ("summary", string(&subject["summary"])),
            ("tags", super::names(&subject["tags"])),
        ] {
            if string(&fields[key]).is_empty() && !value.is_empty() {
                fields[key] = json!(value);
            }
        }
        if let (Ok(s), Ok(e)) = (season.parse::<u32>(), episode.parse::<u32>())
            && s > 0
            && e > 0
            && (string(&fields["episodeSummary"]).is_empty()
                || string(&fields["episodeTitle"]).is_empty())
        {
            let ep = self.bangumi_episode(id, s, e).await?;
            if verified(fields, &ep, s) {
                if string(&fields["episodeSummary"]).is_empty() {
                    fields["episodeSummary"] = json!(first(&ep, &["desc", "summary"]));
                }
                if string(&fields["episodeTitle"]).is_empty() && usable(&string(&ep["name_cn"])) {
                    fields["episodeTitle"] = ep["name_cn"].clone();
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
