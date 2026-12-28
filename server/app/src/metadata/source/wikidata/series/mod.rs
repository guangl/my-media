//! Resolve one Chinese series alias to a verified TVmaze work, never to an episode ID.
use crate::db::{self, Result};
use crate::media::{captions, language};
use crate::metadata::chinese_text;
use crate::metadata::source::{Source, WIKIDATA, collector::normalized_title, fail};
use crate::mymedia::v1::Candidate;
use crate::providers::valid_id;
use chrono::NaiveDate;
use metadata_providers::document::Operation;
use metadata_providers::providers::media::{
    MediaKind,
    wikidata::{claim_values, date, matches_kind, publication_date},
};
use serde_json::{Value, json};

mod season;

fn names<'a>(item: &'a Value, language: &'a str) -> impl Iterator<Item = &'a str> {
    std::iter::once(&item["labels"][language])
        .chain(item["aliases"][language].as_array().into_iter().flatten())
        .filter_map(|label| label["value"].as_str())
        .filter(|name| !name.is_empty() && name.len() <= 512 && !name.chars().any(char::is_control))
}

fn matches_title(item: &Value, title: &str) -> bool {
    matches_kind(item, MediaKind::Series)
        && ["zh", "zh-cn", "zh-hans", "zh-hant", "zh-tw", "zh-hk"]
            .iter()
            .flat_map(|tag| names(item, tag))
            .any(|name| normalized_title(&captions::simplified(name, false)) == title)
}

fn start_year(item: &Value) -> Option<&str> {
    let mut starts = claim_values(item, "P580").filter_map(date);
    let year = starts.next().or_else(|| publication_date(item))?.get(..4)?;
    (year
        .parse::<u16>()
        .is_ok_and(|n| (1870..=2199).contains(&n))
        && starts.all(|date| date.get(..4) == Some(year)))
    .then_some(year)
}

// Missing claims allow the other identifier to be used. Contradictory or
// malformed claims veto the entire match instead of picking the first one.
fn identifier<'a>(item: &'a Value, key: &str) -> Option<&'a str> {
    let mut ids = claim_values(item, key);
    let Some(first) = ids.next() else {
        return Some("");
    };
    let id = first.as_str()?;
    let valid = if key == "P8600" {
        !id.starts_with('0') && valid_id("tvmaze", id)
    } else {
        id.strip_prefix("tt")
            .is_some_and(|n| (7..=12).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
    };
    (valid && ids.all(|other| other == id)).then_some(id)
}

pub(in crate::metadata) struct SeriesMatch {
    pub(in crate::metadata) candidate: Candidate,
    wikidata: String,
    imdb: String,
}

impl SeriesMatch {
    pub(in crate::metadata) fn apply(self, fields: &mut Value, locale: &str) -> Result<()> {
        let source = self.candidate;
        if fields["title"] != source.original
            || fields["date"].as_str().and_then(|d| d.get(..4)) != Some(&source.year)
            || (!self.imdb.is_empty() && fields["imdb"] != self.imdb)
            || fields["_tvmazeEpisode"] != true
        {
            return Err(fail());
        }
        fields["wikidata"] = json!(self.wikidata);
        if language::chinese(locale) {
            fields["title"] = json!(captions::localized(&source.title, false, locale));
            fields["original"] = json!(source.original);
        }
        Ok(())
    }
}

impl Source {
    pub(in crate::metadata) fn series_wikidata(pool: &db::Db, lang: &str) -> Self {
        Self::configured(pool, "wikidata", lang, "tv".into(), WIKIDATA, String::new())
    }

    pub(in crate::metadata) async fn localized_series(
        &self,
        pool: &db::Db,
        title: &str,
        year: &str,
    ) -> Result<Option<SeriesMatch>> {
        let mut wiki = Self::series_wikidata(pool, &self.lang);
        wiki.batch = self.batch.clone();
        wiki.cache = self.cache.clone();
        self.tvmaze_by_alias(&wiki, title, year).await
    }

    async fn tvmaze_by_alias(
        &self,
        wiki: &Source,
        title: &str,
        year: &str,
    ) -> Result<Option<SeriesMatch>> {
        if self.name != "tvmaze" || self.kind != "tv" || !chinese_text(title) {
            return Ok(None);
        }
        let query = captions::simplified(title, false);
        let Some(results) = wiki.typed_results(MediaKind::Series, &query).await? else {
            return Ok(None);
        };
        let title_key = normalized_title(&query);
        let mut selected = None;
        for id in results.ids {
            let item = &results.details["entities"][&id];
            if !matches_title(item, &title_key) {
                continue;
            }
            let Some(start) = start_year(item) else {
                return Ok(None);
            };
            if !year.is_empty() && start != year {
                continue;
            }
            if selected.is_some() {
                return Ok(None);
            }
            selected = Some((id, item, start));
        }
        let Some((wikidata, item, start)) = selected else {
            return Ok(None);
        };
        let (Some(maze), Some(imdb)) = (identifier(item, "P8600"), identifier(item, "P345")) else {
            return Ok(None);
        };
        let id = if !maze.is_empty() {
            maze.to_owned()
        } else {
            // A fuzzy title search only supplies candidate IDs. Require an
            // exact IMDb match, then verify the show detail independently.
            let Some(english) = names(item, "en").next().filter(|_| !imdb.is_empty()) else {
                return Ok(None);
            };
            let hits = self
                .shared(self.document(Operation::Candidates {
                    title: english.into(),
                    year: String::new(),
                    anime: false,
                })?)
                .await?;
            let mut rows = hits
                .as_array()
                .ok_or_else(fail)?
                .iter()
                .map(|row| &row["show"])
                .filter(|row| row["externals"]["imdb"] == imdb);
            let Some(uid) = rows
                .next()
                .and_then(|v| v["id"].as_u64())
                .filter(|id| *id > 0)
            else {
                return Ok(None);
            };
            if rows.next().is_some() {
                return Ok(None);
            }
            uid.to_string()
        };
        let show = self.work_response(&id).await?;
        let mut candidate = self.candidate(&show);
        if candidate.external_id != id
            || candidate.year != start
            || candidate.title.is_empty()
            || NaiveDate::parse_from_str(show["premiered"].as_str().unwrap_or_default(), "%Y-%m-%d")
                .is_err()
            || (!imdb.is_empty() && show["externals"]["imdb"] != imdb)
            || (imdb.is_empty()
                && !names(item, "en")
                    .any(|name| normalized_title(name) == normalized_title(&candidate.title)))
        {
            return Ok(None);
        }
        candidate.original = candidate.title;
        candidate.title = title.trim().to_owned();
        Ok(Some(SeriesMatch {
            candidate,
            wikidata,
            imdb: imdb.to_owned(),
        }))
    }
}

#[cfg(test)]
mod tests;
