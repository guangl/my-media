use crate::infrastructure::db::{Conn, Result, offline};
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

// The page order and the global pending count need every group. Keep just
// references until the cursor has selected the works that need display fields.
struct Work<'a> {
    key: &'a str,
    series: &'a str,
    year: &'a str,
    files: Vec<&'a Card>,
    pending: u32,
    issues: usize,
}

impl<'a> Work<'a> {
    fn new(row: &'a Card) -> Self {
        Self {
            key: &row.identity,
            series: &row.name,
            year: &row.year,
            files: Vec::new(),
            pending: 0,
            issues: 0,
        }
    }

    fn add(&mut self, row: &'a Card) {
        if self.series.is_empty() || (!row.name.is_empty() && row.name.as_str() < self.series) {
            self.series = &row.name;
        }
        self.year = self.year.min(&row.year);
        self.files.push(row);
        if row.issue {
            self.issues += 1;
        } else if row.pending {
            self.pending += 1;
        }
    }

    fn item(self) -> CatalogItem {
        let mut titles = BTreeMap::<&str, usize>::new();
        let mut seasons = BTreeSet::new();
        let mut episodes = BTreeSet::new();
        for row in &self.files {
            if !row.title.is_empty() {
                *titles.entry(&row.title).or_default() += 1;
            }
            if (1..=5).contains(&row.season.len()) && row.season.bytes().all(|v| v.is_ascii_digit())
            {
                seasons.insert(row.season.as_str());
            }
            if !row.episode.is_empty() {
                episodes.insert((&row.season, &row.episode));
            }
        }
        let title = titles
            .into_iter()
            .rev()
            .max_by_key(|(_, n)| *n)
            .map_or(self.series, |(name, _)| name);
        let fields = [
            ("year", self.year.to_owned()),
            ("episodes", episodes.len().to_string()),
            ("files", self.files.len().to_string()),
            ("seasons", seasons.into_iter().collect::<Vec<_>>().join(",")),
            ("issues", self.issues.to_string()),
            ("pending", self.pending.to_string()),
        ]
        .into_iter()
        .map(|(key, value)| FieldValue {
            key: key.into(),
            value,
            ..Default::default()
        })
        .collect();
        CatalogItem {
            id: self
                .files
                .iter()
                .map(|row| &row.id)
                .min()
                .cloned()
                .unwrap_or_default(),
            work_key: self.key.into(),
            series: self.series.into(),
            title: title.into(),
            thumbnail: self
                .files
                .iter()
                .map(|row| &row.thumbnail)
                .filter(|image| !image.is_empty())
                .min()
                .cloned()
                .unwrap_or_default(),
            fields,
            ..Default::default()
        }
    }
}

// Only the unfiltered series grid needs these narrow rows. Search and advanced
// filters retain their SQL ranking and group only their actual matches.
pub(super) async fn list(c: &mut Conn, lib: &str, after: &str) -> Result<CatalogResponse> {
    let rows=sql_query(crate::infrastructure::db::projection::render("SELECT c.id::text,@{id:c} AS identity,c.name,year,title,thumbnail,season,episode,
      held OR broken OR missing_since IS NOT NULL OR root=ANY(l.unavailable) AS issue,
      active OR coalesce(refresh_at<=now(),false) AS pending
      FROM mymedia.catalog_card c JOIN mymedia.library l ON l.id=c.library_id WHERE library_id=$1::uuid"))
        .bind::<Text,_>(lib).load::<Card>(c).await.map_err(offline)?;
    let mut groups = HashMap::new();
    for row in &rows {
        groups
            .entry(row.identity.as_str())
            .or_insert_with(|| Work::new(row))
            .add(row);
    }
    let mut entries: Vec<_> = groups.into_values().collect();
    entries.sort_unstable_by_key(|w| (w.series, w.year, w.key));
    let start = if after.is_empty() {
        0
    } else {
        entries
            .iter()
            .position(|w| w.key == after)
            .map_or(entries.len(), |i| i + 1)
    };
    let mut result = CatalogResponse {
        total: entries.len() as u32,
        pending: entries.iter().map(|work| work.pending).sum(),
        items: entries
            .into_iter()
            .skip(start)
            .take(50)
            .map(Work::item)
            .collect(),
        ..Default::default()
    };
    if start + result.items.len() < result.total as usize
        && let Some(last) = result.items.last()
    {
        result.next = last.work_key.clone();
    }
    Ok(result)
}
