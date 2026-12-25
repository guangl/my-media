use super::{Source, artwork::document};
use crate::db::TextRow;
use crate::db::{self, Result, offline};
use diesel::sql_query;
use diesel::sql_types::{Array, Text};
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};
use std::collections::HashMap;

async fn source(pool: &db::Db) -> Result<Source> {
    Source::load(pool, "bangumi", "zh-CN", "character".into()).await
}

pub(crate) async fn search(pool: &db::Db, name: &str) -> Result<Value> {
    document("character-names", name, async {
        source(pool).await?.characters(name).await
    })
    .await
}

pub(crate) async fn cast(pool: &db::Db, id: &str) -> Result<Value> {
    document("cast", id, async { source(pool).await?.cast(id).await }).await
}

pub(crate) async fn profile(pool: &db::Db, id: &str) -> Result<Value> {
    let mut profile = document("characters", id, async {
        source(pool).await?.character(id).await
    })
    .await?;
    let Some(works) = profile["works"].as_array_mut().filter(|v| !v.is_empty()) else {
        return Ok(profile);
    };
    let ids: Vec<_> = works.iter().filter_map(|w| w["id"].as_str()).collect();
    let rows = sql_query("SELECT DISTINCT ON (external_id) json_build_array(external_id,id)::text data
        FROM mymedia.catalog WHERE provider='bangumi' AND NOT removed AND missing_since IS NULL
        AND external_id=ANY($1) ORDER BY external_id, held, length(season), season, length(episode), episode, id")
        .bind::<Array<Text>,_>(ids).load::<TextRow>(&mut db::connection(pool).await?).await.map_err(offline)?;
    let mut owned = HashMap::new();
    for row in rows {
        let (key, item): (String, String) = serde_json::from_str(&row.data).map_err(offline)?;
        owned.insert(key, item);
    }
    for work in works {
        if let Some(item) = work["id"].as_str().and_then(|key| owned.get(key)) {
            work["itemId"] = json!(item);
        }
    }
    Ok(profile)
}
