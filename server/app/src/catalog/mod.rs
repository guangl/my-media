use crate::db;
use crate::db::{Result, invalid, offline};
use diesel::sql_query;
use diesel::sql_types::Text;
use diesel_async::RunQueryDsl;
pub use edit::change;
pub(crate) use query::filters;
pub use query::list;

mod cards;
pub mod changes;
pub(crate) mod collections;
mod edit;
pub(crate) mod inventory;
mod order;
mod query;
pub(crate) mod versions;
pub(crate) mod watch_order;

pub const FIELDS: &[&str] = &[
    "title",
    "original",
    "aliases",
    "summary",
    "date",
    "rating",
    "votes",
    "country",
    "language",
    "genres",
    "tags",
    "companies",
    "movieSeries",
    "classification",
    "distributors",
    "gallery",
    "tmdbScore",
    "tmdbVotes",
    "bangumiScore",
    "bangumiVotes",
    "imdbScore",
    "imdbVotes",
    "actors",
    "directors",
    "voices",
    "characters",
    "seasonTitle",
    "seasonPoster",
    "landscape",
    "episodeAirDate",
    "episodeTitle",
    "episodeSummary",
    "poster",
    "backdrop",
    "logo",
    "still",
    "status",
    "ended",
    "season",
    "episode",
    "series",
    "mediaType",
    "groupId",
    "bangumiId",
    "imdb",
    "wikidata",
];
/// Prioritize an already queued first import. Never schedule a refresh on a read.
pub(crate) async fn prioritize(c: &mut db::Conn, lib: &str, key: &str) -> Result<usize> {
    if !crate::db::uuid(lib) || !key.starts_with(&format!("{lib}/")) || key.len() > 128 {
        return Err(invalid("作品无效"));
    }
    sql_query(r"WITH pending AS (
        SELECT id FROM mymedia.catalog c WHERE library_id=$1::uuid AND NOT removed
        AND provider='auto' AND external_id='' AND refreshed_at IS NULL AND refresh_at<=now()
        AND refresh_hold IS NULL AND refresh_failures=0 AND refresh_priority=0 AND claim IS NULL AND problem=''
        AND missing_since IS NULL AND NOT held
        AND coalesce(library_id::text||'/tmdb-'||substring(path from '(?i)\[tmdbid=([0-9]+)\]'),
            mymedia.work_key(library_id,series,year,id))=$2
        ORDER BY season,episode,id LIMIT 50 FOR UPDATE SKIP LOCKED)
        UPDATE mymedia.catalog SET refresh_at=now()-interval '1 day' WHERE id IN (SELECT id FROM pending)")
    .bind::<Text,_>(lib).bind::<Text,_>(key).execute(c).await.map_err(offline)
}
