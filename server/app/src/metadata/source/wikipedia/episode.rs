//! Match a single, dated episode in a standard Wikipedia episode table.
use super::attribution;
use crate::media::captions;
use crate::metadata::source::{Source, collector::normalized_title};
use crate::metadata::string;
use chrono::NaiveDate;
use connectrpc::ErrorCode;
use scraper::{ElementRef, Html, Selector};
use serde_json::{Value, json};

fn unique<'a>(node: ElementRef<'a>, query: &str) -> Option<ElementRef<'a>> {
    let selector = Selector::parse(query).ok()?;
    let mut hits = node.select(&selector);
    let hit = hits.next()?;
    hits.next().is_none().then_some(hit)
}

pub(super) fn text(node: ElementRef<'_>) -> String {
    node.text()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn table_season(table: ElementRef<'_>, single: bool) -> Option<u32> {
    let heading = table.prev_siblings().find_map(ElementRef::wrap)?;
    let id = unique(heading, "h2,h3,h4")?.attr("id")?;
    if single && id == "Episodes" {
        return Some(1);
    }
    let suffix = id
        .strip_prefix("Season_")
        .or_else(|| id.strip_prefix("Series_"))?;
    let number = suffix.split_once("_(").map_or(suffix, |(n, _)| n);
    number.parse().ok()
}

pub(super) fn match_page(
    page: &Value,
    fields: &Value,
    season: u32,
    episode: u32,
) -> Option<(String, Value)> {
    let revision = page["revid"].as_u64().filter(|n| *n > 0)?;
    let html = page["text"].as_str().filter(|s| s.len() <= 512 * 1024)?;
    let doc = Html::parse_fragment(html);
    let root = doc.root_element();
    let info = unique(root, "table.infobox.ib-tv")?;
    let title = text(unique(info, ".infobox-above.summary")?);
    let date = info.select(&Selector::parse(".dtstart").ok()?).next()?;
    let imdb = unique(root, "a[href^='https://www.imdb.com/title/']")?.attr("href")?;
    if normalized_title(&title) != normalized_title(fields["title"].as_str()?)
        || text(date) != fields["date"]
        || imdb != format!("https://www.imdb.com/title/{}/", fields["imdb"].as_str()?)
    {
        return None;
    }
    let selector = Selector::parse("table.wikiepisodetable").ok()?;
    let single = root.select(&selector).count() == 1;
    let mut tables = root
        .select(&selector)
        .filter(|table| table_season(*table, single) == Some(season));
    let table = tables.next()?;
    if tables.next().is_some() {
        return None;
    }
    table_summary(table, fields, season, episode, revision, "en")
}

pub(super) fn table_summary(
    table: ElementRef<'_>,
    fields: &Value,
    season: u32,
    episode: u32,
    revision: u64,
    language: &str,
) -> Option<(String, Value)> {
    // Multi-season lists number the row header across the series. Only the
    // adjacent, explicitly labelled "in season" column identifies the chapter.
    let in_season = table
        .select(&Selector::parse("th[scope=col]").ok()?)
        .nth(1)
        .is_some_and(|h| {
            if language == "zh" {
                return matches!(text(h).as_str(), "集數（季）" | "集数（季）");
            }
            matches!(
                normalized_title(&text(h)).as_str(),
                "no. inseason" | "no. in season" | "no. inseries" | "no. in series"
            )
        });
    if (language == "zh" || season > 1) && !in_season {
        return None;
    }
    let rows = Selector::parse("tr.module-episode-list-row").ok()?;
    let number = episode.to_string();
    let mut matching = table.select(&rows).filter(|row| {
        row.child_elements()
            .nth(usize::from(in_season))
            .is_some_and(|cell| text(cell) == number)
    });
    let row = matching.next()?;
    let header = unique(row, "th[scope=row]")?;
    let overall = text(header).parse::<u32>().ok()?;
    let anchor = header.attr("id")?;
    let name = text(unique(row, "td.summary")?);
    let name = name.trim_matches(['"', '“', '”']);
    let name = if language == "en" && season == 1 && episode == 1 {
        name.strip_suffix(" (Pilot)").unwrap_or(name)
    } else {
        name
    };
    let normalize = |title: &str| {
        let title = normalized_title(title);
        if language == "zh" {
            captions::simplified(&title, false)
        } else {
            title
        }
    };
    if matching.next().is_some()
        || anchor != format!("ep{overall}")
        || (season == 1 && overall != episode)
        || (season > 1 && overall <= episode)
        || normalize(name) != normalize(fields["episodeTitle"].as_str()?)
        || text(unique(row, ".dtstart")?) != fields["episodeAirDate"]
    {
        return None;
    }
    let next = row.next_siblings().find_map(ElementRef::wrap)?;
    let summary = text(unique(next, "td.description > .shortSummaryText")?);
    if next.attr("class")? != "expand-child"
        || !(20..=2400).contains(&summary.chars().count())
        || summary.contains(['<', '>', '\0'])
        || summary.contains("://")
        || normalize(&summary) == normalize(&string(&fields["summary"]))
    {
        return None;
    }
    Some((summary, attribution(revision, anchor, language)))
}

impl Source {
    pub(in crate::metadata) async fn supplement_episode_summary(
        &self,
        fields: &mut Value,
        season: &str,
        episode: &str,
    ) -> Option<()> {
        let season = season.parse::<u32>().ok().filter(|n| *n > 0)?;
        let episode = episode.parse::<u32>().ok().filter(|n| *n > 0)?;
        let title = string(&fields["title"]);
        let id = fields["imdb"].as_str()?.strip_prefix("tt")?;
        let date = |k: &str| NaiveDate::parse_from_str(fields[k].as_str()?, "%Y-%m-%d").ok();
        if self.name != "wikipedia"
            || !string(&fields["episodeSummary"]).is_empty()
            || title.is_empty()
            || title.len() > 200
            || title.contains(['/', '\\', '#', '|'])
            || title.chars().any(char::is_control)
            || !(7..=10).contains(&id.len())
            || !id.bytes().all(|c| c.is_ascii_digit())
            || string(&fields["episodeTitle"]).is_empty()
            || date("episodeAirDate")? < date("date")?
        {
            return None;
        }
        for name in [title.clone(), format!("{title} (TV series)")] {
            let req = self.wikipedia_request().query(&[
                ("action", "parse"),
                ("page", &name),
                ("prop", "text|revid"),
            ]);
            let data = match self.shared(req).await {
                Ok(data) => data,
                Err(error) if error.code == ErrorCode::NotFound => continue,
                Err(_) => return None,
            };
            if data["parse"]["title"] != name {
                return None;
            }
            // Try a disambiguated title for a non-series page, never after a
            // conflicting series or episode has already been identified.
            let html = data["parse"]["text"].as_str()?;
            if !html.contains("wikiepisodetable") && !html.contains("ib-tv") {
                continue;
            }
            let (summary, source) = match_page(&data["parse"], fields, season, episode)?;
            fields["episodeSummary"] = json!(summary);
            fields["_episodeSummarySource"] = source;
            return Some(());
        }
        None
    }
}
