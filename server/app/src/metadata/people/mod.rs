use super::{Source, artwork::document};
use crate::infrastructure::db::ValueRow;
use crate::infrastructure::db::{self, Result, offline};
use diesel::sql_query;
use diesel::sql_types::{Array, Text};
use diesel_async::RunQueryDsl;
use metadata_providers::fields::{Profile, link_credits};
use serde_json::Value;

pub(crate) async fn search(pool: &db::Db, name: &str) -> Result<Value> {
    document("names", name, async {
        Source::profile(pool, Profile::Person)?.people(name).await
    })
    .await
}

pub(super) async fn record(pool: &db::Db, id: &str) -> Result<Value> {
    document("people", id, async {
        Source::profile(pool, Profile::Person)?.person(id).await
    })
    .await
}
pub(crate) async fn profile(pool: &db::Db, id: &str) -> Result<Value> {
    let mut person = record(pool, id).await?;
    let Some(works) = person["works"].as_array_mut().filter(|w| !w.is_empty()) else {
        return Ok(person);
    };
    let ids: Vec<_> = works.iter().filter_map(|w| w["id"].as_str()).collect();
    let rows = sql_query(include_str!("owned.sql"))
        .bind::<Array<Text>, _>(ids)
        .bind::<Text, _>(Profile::Person.source().0)
        .load::<ValueRow>(&mut *db::connection(pool).await?)
        .await
        .map_err(offline)?;
    let entries = rows
        .into_iter()
        .map(|row| serde_json::from_value(row.data))
        .collect::<serde_json::Result<Vec<_>>>()
        .map_err(offline)?;
    link_credits(works, &entries);
    Ok(person)
}
