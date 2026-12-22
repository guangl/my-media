pub(crate) use super::provider::valid_person as valid;
use super::{Data, Source, artwork::document};
use crate::db::{self, Result, offline};
use diesel::sql_query;
use diesel::sql_types::{Array, Text};
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};
use std::collections::HashMap;

pub(crate) async fn search(pool: &db::Db, name: &str) -> Result<Value> {
    document("names", name, async {
        Source::load(pool, "tmdb", "zh-CN", "person".into())
            .await?
            .people(name)
            .await
    })
    .await
}

pub(super) async fn record(pool: &db::Db, id: &str) -> Result<Value> {
    document("people", id, async {
        Source::load(pool, "tmdb", "zh-CN", "person".into())
            .await?
            .person(id)
            .await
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
        .load::<Data>(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
    let mut owned = HashMap::new();
    for row in rows {
        let (key, item, favorite): (String, String, bool) =
            serde_json::from_str(&row.data).map_err(offline)?;
        owned.insert(key, (item, favorite));
    }
    for w in works {
        if let Some((item, favorite)) = owned.get(&format!(
            "{}:{}",
            w["kind"].as_str().unwrap_or_default(),
            w["id"].as_str().unwrap_or_default()
        )) {
            w["itemId"] = json!(item);
            w["favorite"] = json!(favorite);
        }
    }
    Ok(person)
}
