use crate::db::{Conn, Result, offline};
use crate::mymedia::v1::{CatalogItem, CatalogResponse, FieldValue};
use diesel::{
    QueryableByName, sql_query,
    sql_types::{Bool, Text},
};
use diesel_async::RunQueryDsl;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(QueryableByName)]
struct Card {
    #[diesel(sql_type=Text)]
    id: String,
    #[diesel(sql_type=Text)]
    identity: String,
    #[diesel(sql_type=Text)]
    name: String,
    #[diesel(sql_type=Text)]
    year: String,
    #[diesel(sql_type=Text)]
    title: String,
    #[diesel(sql_type=Text)]
    thumbnail: String,
    #[diesel(sql_type=Text)]
    season: String,
    #[diesel(sql_type=Text)]
    episode: String,
    #[diesel(sql_type=Bool)]
    issue: bool,
    #[diesel(sql_type=Bool)]
    pending: bool,
}

#[derive(Default)]
struct Work {
    titles: BTreeMap<String, usize>,
    episodes: BTreeSet<(String, String)>,
    seasons: BTreeSet<String>,
    files: usize,
    pending: u32,
    issues: usize,
}

fn minimum(current: &mut String, value: String) {
    if current.is_empty() || (!value.is_empty() && value < *current) {
        *current = value;
    }
}

// Only the unfiltered series grid needs these narrow rows. Search and advanced
// filters retain their SQL ranking and group only their actual matches.
pub(super) async fn list(c: &mut Conn, lib: &str, after: &str) -> Result<CatalogResponse> {
    let rows=sql_query("SELECT c.id::text,identity,c.name,year,title,thumbnail,season,episode,
      held OR broken OR missing_since IS NOT NULL OR root=ANY(l.unavailable) AS issue,
      active OR coalesce(refresh_at<=now(),false) AS pending
      FROM mymedia.catalog_card c JOIN mymedia.library l ON l.id=c.library_id WHERE library_id=$1::uuid")
        .bind::<Text,_>(lib).load::<Card>(c).await.map_err(offline)?;
    let mut groups = HashMap::new();
    let mut result = CatalogResponse::default();
    for row in rows {
        let (card, year, w) = groups.entry(row.identity.clone()).or_insert_with(|| {
            (
                CatalogItem {
                    work_key: row.identity,
                    ..Default::default()
                },
                row.year.clone(),
                Work::default(),
            )
        });
        minimum(&mut card.id, row.id);
        minimum(&mut card.series, row.name);
        minimum(&mut card.thumbnail, row.thumbnail);
        if row.year < *year {
            *year = row.year
        }
        if !row.title.is_empty() {
            *w.titles.entry(row.title).or_default() += 1;
        }
        if !row.season.is_empty()
            && row.season.len() <= 5
            && row.season.bytes().all(|v| v.is_ascii_digit())
        {
            w.seasons.insert(row.season.clone());
        }
        if !row.episode.is_empty() {
            w.episodes.insert((row.season, row.episode));
        }
        w.files += 1;
        if row.issue {
            w.issues += 1
        } else if row.pending {
            w.pending += 1;
            result.pending += 1;
        }
    }
    let mut entries: Vec<_> = groups.into_values().collect();
    entries.sort_unstable_by(|(a, y, _), (b, z, _)| {
        (&a.series, y, &a.work_key).cmp(&(&b.series, z, &b.work_key))
    });
    result.total = entries.len() as u32;
    let start = if after.is_empty() {
        0
    } else {
        entries
            .iter()
            .position(|(a, _, _)| a.work_key == after)
            .map_or(entries.len(), |i| i + 1)
    };
    for (mut card, year, w) in entries.into_iter().skip(start).take(50) {
        card.title = w
            .titles
            .into_iter()
            .rev()
            .max_by_key(|(_, n)| *n)
            .map_or_else(|| card.series.clone(), |(name, _)| name);
        card.fields = [
            ("year", year),
            ("episodes", w.episodes.len().to_string()),
            ("files", w.files.to_string()),
            (
                "seasons",
                w.seasons.into_iter().collect::<Vec<_>>().join(","),
            ),
            ("issues", w.issues.to_string()),
            ("pending", w.pending.to_string()),
        ]
        .into_iter()
        .map(|(key, value)| FieldValue {
            key: key.into(),
            value,
            ..Default::default()
        })
        .collect();
        result.items.push(card);
    }
    if start + result.items.len() < result.total as usize
        && let Some(last) = result.items.last()
    {
        result.next = last.work_key.clone();
    }
    Ok(result)
}
