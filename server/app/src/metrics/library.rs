use crate::{catalog::inventory::rollup, db};
use diesel::{
    QueryableByName, sql_query,
    sql_types::{Bool, Double, Nullable, Text},
};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use futures_util::TryStreamExt;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(QueryableByName)]
struct Media {
    #[diesel(sql_type=Nullable<Text>)]
    codec: Option<String>,
    #[diesel(sql_type=Nullable<Text>)]
    resolution: Option<String>,
    #[diesel(sql_type=Text)]
    bytes: String,
    #[diesel(sql_type=Double)]
    duration: f64,
    #[diesel(sql_type=Bool)]
    recent: bool,
    #[diesel(sql_type=Bool)]
    hdr: bool,
    #[diesel(sql_type=Bool)]
    no_chinese: bool,
}

#[derive(Serialize)]
struct Inventory {
    gaps: usize,
    files: usize,
    works: usize,
    seasons: usize,
    episodes: usize,
    unavailable: usize,
    problems: usize,
    unmatched: usize,
}

#[derive(Default, Serialize)]
struct Technical {
    codecs: HashMap<String, usize>,
    pixels: HashMap<String, usize>,
    bytes: u64,
    seconds: f64,
    hdr: usize,
    recent: usize,
    no_chinese: usize,
}

pub(super) async fn fill(c: &mut AsyncPgConnection, library: &mut Value) -> db::Result<()> {
    let lib = library["id"].as_str().unwrap_or_default();
    // Release file identities and deduplication sets before streaming media properties.
    let inventory = inventory(c, lib).await?;
    let technical = technical(c, lib).await?;
    if let Some(row) = library.as_object_mut() {
        for totals in [
            serde_json::to_value(inventory),
            serde_json::to_value(technical),
        ] {
            if let Value::Object(fields) = totals.map_err(db::offline)? {
                row.extend(fields);
            }
        }
    }
    Ok(())
}

async fn inventory(c: &mut AsyncPgConnection, lib: &str) -> db::Result<Inventory> {
    let files = rollup::files(c, lib).await?;
    let gaps = rollup::count_gaps(c, lib, &files).await?;
    let mut works = HashSet::new();
    let mut seasons = HashSet::new();
    let mut episodes = HashSet::new();
    let (mut unavailable, mut problems, mut unmatched) = (0, 0, 0);
    for f in &files {
        let key = (&f.series, &f.year);
        works.insert(key);
        if !f.season.is_empty() {
            seasons.insert((key, &f.season));
        }
        if !f.episode.is_empty() {
            episodes.insert((key, &f.season, &f.episode));
        }
        unavailable += usize::from(f.unavailable);
        problems += usize::from(f.broken);
        unmatched += usize::from(f.external_id.is_empty());
    }
    Ok(Inventory {
        gaps,
        files: files.len(),
        works: works.len(),
        seasons: seasons.len(),
        episodes: episodes.len(),
        unavailable,
        problems,
        unmatched,
    })
}

async fn technical(c: &mut AsyncPgConnection, lib: &str) -> db::Result<Technical> {
    let mut totals = Technical::default();
    // Keep UUID order for reproducible duration sums. Stream only scalar
    // columns in this transaction instead of restarting a query every 512 rows.
    let mut rows = sql_query(
        "SELECT media_info->>'video' codec,media_info->>'resolution' resolution,
         coalesce(media_info->>'hdr'='yes',false) hdr,
         coalesce(media_info->>'captionReview'='missing',false)
           AND coalesce(media_info->>'chinese','')<>'yes'
           AND coalesce(media_info->>'sidecar','no')<>'yes' no_chinese,
         coalesce((media_info->>'duration')::float8,0) duration,split_part(fingerprint,':',3) bytes,
         added_at>now()-interval '24 hours' recent
         FROM mymedia.catalog WHERE library_id=$1::uuid AND NOT removed ORDER BY id",
    )
    .bind::<Text, _>(lib)
    .load_stream::<Media>(c)
    .await
    .map_err(db::offline)?;
    while let Some(m) = rows.try_next().await.map_err(db::offline)? {
        if let Some(codec) = m.codec {
            *totals.codecs.entry(codec).or_default() += 1;
        }
        if let Some(resolution) = m.resolution {
            *totals.pixels.entry(resolution).or_default() += 1;
        }
        totals.bytes = totals.bytes.saturating_add(m.bytes.parse().unwrap_or(0));
        totals.seconds += m.duration;
        totals.hdr += usize::from(m.hdr);
        totals.recent += usize::from(m.recent);
        totals.no_chinese += usize::from(m.no_chinese);
    }
    Ok(totals)
}
