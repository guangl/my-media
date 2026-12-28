use super::{Source, artwork::document};
use crate::infrastructure::db::ValueRow;
use crate::infrastructure::db::{self, Result, offline};
use diesel::sql_query;
use diesel::sql_types::{Array, Text};
use diesel_async::RunQueryDsl;
use serde_json::Value;

fn source(pool: &db::Db) -> Result<Source> {
    Source::profile(pool, metadata_providers::fields::Profile::Character)
}

pub(crate) async fn search(pool: &db::Db, name: &str) -> Result<Value> {
    document("character-names", name, async {
        source(pool)?.characters(name).await
    })
    .await
}

pub(crate) async fn cast(pool: &db::Db, id: &str) -> Result<Value> {
    document("cast", id, async { source(pool)?.cast(id).await }).await
}

pub(crate) async fn profile(pool: &db::Db, id: &str) -> Result<Value> {
    let mut profile = document("characters", id, async {
        source(pool)?.character(id).await
    })
    .await?;
    let Some(works) = profile["works"].as_array_mut().filter(|v| !v.is_empty()) else {
        return Ok(profile);
    };
    let ids: Vec<_> = works.iter().filter_map(|w| w["id"].as_str()).collect();
    let rows = sql_query(
        "SELECT provider,external_id,id,held,season,episode FROM mymedia.catalog_item
       WHERE NOT removed AND missing_since IS NULL AND external_id=ANY($1)",
    )
    .bind::<Array<Text>, _>(ids)
    .load::<ValueRow>(&mut *db::connection(pool).await?)
    .await
    .map_err(offline)?;
    metadata_core::catalog::link_characters(works, rows.into_iter().map(|row| row.data).collect());
    Ok(profile)
}
