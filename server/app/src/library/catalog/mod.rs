use crate::infrastructure::db;
use crate::infrastructure::db::{Result, invalid, offline};
use diesel::sql_query;
use diesel::sql_types::Text;
use diesel_async::RunQueryDsl;
pub use edit::change;
pub use metadata_providers::matching::FIELDS;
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

/// Prioritize an already queued first import. Never schedule a refresh on a read.
pub(crate) async fn prioritize(c: &mut db::Conn, lib: &str, key: &str) -> Result<usize> {
    if !crate::infrastructure::db::uuid(lib)
        || !key.starts_with(&format!("{lib}/"))
        || key.len() > 128
    {
        return Err(invalid("作品无效"));
    }
    sql_query(crate::infrastructure::db::projection::render(r"WITH pending AS (
        SELECT id FROM mymedia.catalog_item c WHERE library_id=$1::uuid AND NOT removed
        AND provider=@{automatic_provider} AND external_id='' AND refreshed_at IS NULL AND refresh_at<=now()
        AND refresh_hold IS NULL AND refresh_failures=0 AND refresh_priority=0 AND claim IS NULL AND problem=''
        AND missing_since IS NULL AND NOT held
        AND @{id}=$2
        ORDER BY season,episode,id LIMIT 50 FOR UPDATE SKIP LOCKED)
        UPDATE mymedia.catalog_item SET refresh_at=now()-interval '1 day' WHERE id IN (SELECT id FROM pending)"))
    .bind::<Text,_>(lib).bind::<Text,_>(key).execute(c).await.map_err(offline)
}
