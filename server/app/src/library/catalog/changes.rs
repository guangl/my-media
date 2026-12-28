use crate::infrastructure::db::ValueRow;
use crate::infrastructure::db::uuid;
use crate::infrastructure::db::{self, Result, invalid, offline};
use crate::mymedia::v1::{CatalogRequest, LibraryChangesResponse};
use diesel::{
    sql_query,
    sql_types::{BigInt, Text},
};
use diesel_async::RunQueryDsl;
use std::collections::HashSet;

#[derive(serde::Deserialize)]
struct Batch {
    reset: bool,
    more: bool,
    cursor: String,
    ids: Vec<String>,
}

pub async fn read(
    pool: &db::Db,
    search: &crate::library::search::Search,
    cursor: &str,
) -> Result<LibraryChangesResponse> {
    let (seq, anchor, last) = if cursor.is_empty() {
        (-1, "", "")
    } else {
        let bad = || invalid("片库同步游标无效");
        let mut parts = cursor.splitn(3, ':');
        let seq = parts
            .next()
            .and_then(|s| s.parse::<i64>().ok())
            .ok_or_else(bad)?;
        let anchor = parts.next().ok_or_else(bad)?;
        let last = parts.next().ok_or_else(bad)?;
        if seq < 0
            || (seq == 0 && !anchor.is_empty())
            || (seq > 0 && !uuid(anchor))
            || (last != "-" && !uuid(last))
        {
            return Err(bad());
        }
        (seq, anchor, last)
    };
    let mut conn = db::connection(pool).await?;
    let raw = sql_query(include_str!("changes.sql"))
        .bind::<BigInt, _>(seq)
        .bind::<Text, _>(anchor)
        .bind::<Text, _>(last)
        .get_result::<ValueRow>(&mut *conn)
        .await
        .map_err(offline)?;
    drop(conn);
    let batch: Batch = serde_json::from_value(raw.data).map_err(offline)?;
    let mut seen = HashSet::new();
    let ids: Vec<_> = batch
        .ids
        .into_iter()
        .filter(|id| seen.insert(id.clone()))
        .collect();
    let items = if ids.is_empty() {
        vec![]
    } else {
        super::list(
            pool,
            search,
            CatalogRequest {
                item_ids: ids.clone(),
                skip_stats: true,
                include_progress: true,
                ..Default::default()
            },
        )
        .await?
        .items
    };
    let removed = ids
        .into_iter()
        .filter(|id| !items.iter().any(|c| c.id == *id))
        .collect();
    Ok(LibraryChangesResponse {
        items,
        removed,
        reset: batch.reset,
        more: batch.more,
        cursor: batch.cursor,
        ..Default::default()
    })
}
