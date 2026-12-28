use super::{HTTP, Source, fail, first, string};
use crate::db::Result;
use crate::metadata::{chinese_field, chinese_text, tagged_chinese};
use crate::mymedia::v1::Candidate;
use crate::providers::valid_id;
use chrono::NaiveDate;
use connectrpc::ConnectError;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::time::Duration;
use unicode_normalization::UnicodeNormalization;

pub(super) fn usable(title: &str) -> bool {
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
    let numbered = compact.starts_with('第')
        && number.len() < compact.len()
        && number
            .chars()
            .all(|c| "零〇一二三四五六七八九十百千万两".contains(c));
    !numbered
        && !compact.is_empty()
        && !number
            .chars()
            .all(|c| c.is_ascii_digit() || ('０'..='９').contains(&c))
}

// Choose each field independently. A translated title need not have a synopsis.
fn localized(data: &Value, key: &str, lang: &str, original: &str, episode: bool) -> (String, bool) {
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
            .find(|s| accept(s) && (code != "zh" || !crate::metadata::foreign_script(s)))
    };
    if let Some(text) = translation(language, Some(region)).or_else(|| translation(language, None))
    {
        // A locale row can repeat the original English title or description.
        let translated = language == "zh" && tagged_chinese(&text);
        return (text, translated);
    }
    // Some locale responses contain English even when Japanese is available.
    // Check the untagged Chinese value before trying the original language.
    if language == "zh" && episode {
        let direct = string(&data[key]);
        if accept(&direct) && chinese_text(&direct) {
            return (direct, true);
        }
        if let Some(text) = translation("ja", None) {
            return (text, false);
        }
    }
    let text = Some(string(&data[key]))
        .filter(accept)
        .or_else(|| translation(original, None))
        .or_else(|| translation("en", None))
        .unwrap_or_default();
    (text, false)
}

pub(super) fn tmdb_work(v: &Value, fields: &mut Value, language: &str, movie: bool) {
    let original = string(&v["original_language"]);
    for (key, field) in [
        (if movie { "title" } else { "name" }, "title"),
        ("overview", "summary"),
    ] {
        let (text, translated) = localized(v, key, language, &original, false);
        if translated {
            fields["_zh"][field] = json!(true);
        }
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
    for (key, field) in [("name", "episodeTitle"), ("overview", "episodeSummary")] {
        let (text, translated) = localized(ep, key, language, &original, true);
        fields[field] = json!(text);
        fields["_zh"][field] = json!(translated);
    }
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

pub(in crate::metadata) fn normalized_title(title: &str) -> String {
    // The scanner already uses NFKC for filenames. Apply the same transform to
    // provider labels while retaining punctuation, numbers and year checks.
    title
        .nfkc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn unique_match(hits: &[Candidate], title: &str, year: &str) -> Option<String> {
    let title = normalized_title(title);
    if title.is_empty() {
        return None;
    }
    let mut matches = hits.iter().filter(|hit| {
        (year.is_empty() || hit.year == year)
            && (normalized_title(&hit.title) == title || normalized_title(&hit.original) == title)
    });
    let first = matches.next()?;
    matches
        .all(|hit| hit.external_id == first.external_id)
        .then(|| first.external_id.clone())
}

// A season response can replace an episode lookup only when it identifies a
// single regular episode. Leave translation fallback to the detail endpoint.
fn listed_episode(data: &Value, tmdb: bool, id: &str, season: u32, episode: u32) -> Option<Value> {
    let (rows, s, e, date) = if tmdb {
        if data["season_number"] != season {
            return None;
        }
        (
            &data["episodes"],
            "season_number",
            "episode_number",
            "air_date",
        )
    } else {
        (data, "season", "number", "airdate")
    };
    let mut matches = rows
        .as_array()?
        .iter()
        .filter(|row| row[s] == season && row[e] == episode);
    let row = matches.next()?;
    if matches.next().is_some() || string(&row["name"]).is_empty() {
        return None;
    }
    NaiveDate::parse_from_str(row[date].as_str()?, "%Y-%m-%d").ok()?;
    if tmdb
        && (string(&row["show_id"]) != id
            || !usable(row["name"].as_str()?)
            || !chinese_text(row["name"].as_str()?)
            || !chinese_text(row["overview"].as_str()?)
            || !row["still_path"].as_str()?.starts_with('/'))
    {
        return None;
    }
    Some(row.clone())
}

fn complete_subject<'a>(subject: &'a Value, id: &str) -> Option<Vec<&'a Value>> {
    let count = subject["eps_count"].as_u64()?;
    if string(&subject["id"]) != id || subject["type"] != 2 || count == 0 {
        return None;
    }
    let rows: Vec<_> = subject["eps"]
        .as_array()?
        .iter()
        .filter(|ep| ep["type"] == 0)
        .collect();
    let mut seen = HashSet::new();
    (rows.len() as u64 == count
        && rows.iter().enumerate().all(|(i, ep)| {
            let episode = string(&ep["id"]);
            number(ep, false) == Some(i as u64 + 1)
                && ep.get("subject_id").is_none_or(|v| string(v) == id)
                && valid_id("bangumi", &episode)
                && seen.insert(episode)
        }))
    .then_some(rows)
}

fn anibt_series(data: &Value, id: &str) -> Option<Value> {
    if data["ok"] != true {
        return None;
    }
    let mut matches = data["data"]["byWeekday"]
        .as_array()?
        .iter()
        .filter_map(|day| day["animes"].as_array())
        .flatten()
        .filter(|row| string(&row["bgmId"]) == id && row["kind"] == "TV");
    let row = matches.next()?;
    let title = first(&row["title"], &["chinese", "primary", "japanese"]);
    if matches.next().is_some() || title.is_empty() {
        return None;
    }
    let poster = row["cover"]
        .as_str()
        .filter(|s| s.starts_with("https://r2.anibt.net/anime_covers/"))
        .unwrap_or_default();
    Some(
        json!({"title":title,"original":row["title"]["japanese"],"poster":poster,"date":row["premiereDate"],"bangumiId":id,"mediaType":"tv","_anibt":row["animeId"]}),
    )
}

impl Source {
    pub(in crate::metadata) async fn anibt(&self, id: &str) -> Option<Value> {
        if self.base != "https://api.bgm.tv/v0" || !valid_id("bangumi", id) {
            return None;
        }
        // Public endpoint. Never forward a provider token or personal RSS URL.
        let data = self
            .shared(HTTP.get(format!("https://anibt.net/api/seasons/anime?bgmId={id}")))
            .await
            .ok()?;
        anibt_series(&data, id)
    }

    pub(super) async fn batch_episode(&self, id: &str, season: u32, episode: u32) -> Option<Value> {
        if self.batch.is_none() || season == 0 || episode == 0 {
            return None;
        }
        let path = match self.name.as_str() {
            "tmdb" if self.lang == "zh-CN" => format!("/tv/{id}/season/{season}"),
            "tvmaze" => format!("/shows/{id}/episodes?specials=1"),
            _ => return None,
        };
        let data = self.shared(self.get(&path)).await.ok()?;
        listed_episode(&data, self.name == "tmdb", id, season, episode)
    }

    pub(in crate::metadata) async fn resolve(
        &self,
        existing: &str,
        title: &str,
        year: &str,
        anime: bool,
        unresolved: &mut Vec<Candidate>,
    ) -> Result<Option<String>> {
        if !existing.is_empty() {
            return Ok(Some(existing.to_owned()));
        }
        if self.name == "wikidata" {
            return Ok(None);
        }
        let hits = self.candidates(title, year, anime).await?;
        let matched = unique_match(&hits, title, year);
        if matched.is_none() {
            unresolved.extend(hits);
        }
        Ok(matched)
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
            let page = match self
                .episode_document(
                    &format!("?subject_id={id}&type={kind}&limit=100&offset={offset}"),
                    Duration::from_secs(8),
                )
                .await
            {
                Ok(page) => page,
                Err(error)
                    if Self::transient(&error)
                        && offset == 0
                        && !special
                        && self.name == "bangumi"
                        && valid_id("bangumi", id) =>
                {
                    // Stay on the configured origin, including loopback fixtures.
                    // The public legacy endpoint takes no account credentials.
                    let base = self.base.strip_suffix("/v0").unwrap_or(&self.base);
                    let request = HTTP
                        .get(format!("{base}/subject/{id}?responseGroup=large"))
                        .timeout(Duration::from_secs(5));
                    let subject = self
                        .shared_checked(request, &|data| {
                            string(&data["id"]) == id && data["type"] == 2
                        })
                        .await?;
                    let rows = complete_subject(&subject, id).ok_or(error)?;
                    for (i, ep) in rows.into_iter().enumerate() {
                        visit(i as u64 + 1, ep)?;
                    }
                    return Ok(());
                }
                Err(error) => return Err(error),
            };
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
                    return Err(ConnectError::failed_precondition(
                        "分集编号重复，无法唯一匹配",
                    ));
                }
                hit = Some(ep.clone());
            }
            Ok(())
        });
        tokio::time::timeout(Duration::from_secs(24), scan)
            .await
            .map_err(|_| ConnectError::deadline_exceeded("分集列表响应超时"))??;
        hit.ok_or_else(|| {
            ConnectError::not_found(format!("分集表中没有第 {episode} 集，请核对条目和集号"))
        })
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
        let subject = self.shared(self.get(&format!("/subjects/{id}"))).await?;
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
            ("tags", super::detail::names(&subject["tags"])),
        ] {
            if !value.is_empty()
                && (string(&fields[key]).is_empty()
                    || (key != "tags" && !chinese_field(fields, key) && chinese_text(&value)))
            {
                fields[key] = json!(value);
            }
        }
        if let (Ok(s), Ok(e)) = (season.parse::<u32>(), episode.parse::<u32>())
            && s > 0
            && e > 0
            && (!chinese_field(fields, "episodeSummary") || !chinese_field(fields, "episodeTitle"))
        {
            let ep = self.bangumi_episode(id, s, e).await?;
            if verified(fields, &ep, s) {
                let summary = first(&ep, &["desc", "summary"]);
                if string(&fields["episodeSummary"]).is_empty()
                    || (!chinese_field(fields, "episodeSummary") && chinese_text(&summary))
                {
                    fields["episodeSummary"] = json!(summary);
                }
                if !chinese_field(fields, "episodeTitle") && usable(&string(&ep["name_cn"])) {
                    fields["episodeTitle"] = ep["name_cn"].clone();
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
