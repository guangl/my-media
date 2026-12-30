//! The portrait cache is independent of movie revisions, display names and TMDB.
use super::endpoint;
use crate::infrastructure::{
    db::{self, Database, Result, ValueRow, offline},
    resources,
};
use crate::library::poster;
use diesel::{
    sql_query,
    sql_types::{Nullable, Text},
};
use diesel_async::RunQueryDsl;
use metadata_providers::{av::credits::CreditNames, transfer::Query};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc, time::Duration};
use tokio::{fs, time::sleep};

fn entry(id: i64) -> PathBuf {
    db::data()
        .join("shared/metadata/actresses")
        .join(id.to_string())
}

async fn cached(id: i64) -> Option<String> {
    let path = fs::read_to_string(entry(id)).await.ok()?;
    (poster::cover_width(&path).await > 0).then_some(path)
}

// Older favorites have only a name. Never resolve an ambiguous name by row order.
pub(crate) async fn portrait(
    pool: &db::Db,
    id: Option<String>,
    name: Option<String>,
) -> Result<Option<String>> {
    let rows = sql_query("SELECT a.r18_id FROM mymedia.av_actress a
        WHERE (a.id=$1::uuid OR a.display_name=$2) AND EXISTS (
            SELECT FROM mymedia.av_actress_item i JOIN mymedia.catalog_item c ON c.id=i.item_id
            WHERE i.actress_id=a.id AND c.library_id=a.library_id AND NOT c.removed AND c.provider=$3
        ) LIMIT 2")
        .bind::<Nullable<Text>,_>(id)
        .bind::<Nullable<Text>,_>(name)
        .bind::<Text,_>(CreditNames::PROVIDER)
        .load::<ValueRow>(&mut *db::connection(pool).await?).await.map_err(offline)?;
    if let [row] = rows.as_slice()
        && let Some(source) = row.data["r18_id"].as_i64()
    {
        return Ok(cached(source).await);
    }
    Ok(None)
}

async fn collect(id: i64, code: &str) -> Option<()> {
    let bytes = endpoint()
        .ok()?
        .transfer(Query::Portrait(code.into(), id))
        .await
        .ok()?;
    let path = poster::import_bytes(bytes, &format!("actress-{id}")).await?;
    let file = entry(id);
    fs::create_dir_all(file.parent()?).await.ok()?;
    let temp = file.with_extension("tmp");
    fs::write(&temp, path).await.ok()?;
    fs::rename(temp, file).await.ok()
}

async fn candidates(pool: &db::Db) -> Result<BTreeMap<i64, Vec<String>>> {
    let rows = sql_query(
        "SELECT DISTINCT a.r18_id,c.external_id FROM mymedia.av_actress a
        JOIN mymedia.av_actress_item i ON i.actress_id=a.id
        JOIN mymedia.catalog_item c ON c.id=i.item_id AND c.library_id=a.library_id
        WHERE a.r18_id IS NOT NULL AND NOT c.removed AND c.provider=$1 AND c.external_id<>''
        ORDER BY 1,2",
    )
    .bind::<Text, _>(CreditNames::PROVIDER)
    .load::<ValueRow>(&mut *db::connection(pool).await?)
    .await
    .map_err(offline)?;
    let mut result = BTreeMap::<i64, Vec<String>>::new();
    for row in rows {
        if let (Some(id), Some(code)) = (
            row.data["r18_id"].as_i64(),
            row.data["external_id"].as_str(),
        ) {
            result.entry(id).or_default().push(code.to_owned());
        }
    }
    Ok(result)
}

pub(crate) async fn monitor(database: Arc<Database>) {
    let mut attempt = 0usize;
    loop {
        sleep(Duration::from_secs(if attempt == 0 { 5 } else { 300 })).await;
        let Ok(pool) = database.ready().await else {
            continue;
        };
        let Ok(people) = candidates(pool).await else {
            tracing::warn!("读取待补采头像失败");
            sleep(Duration::from_secs(60)).await;
            continue;
        };
        let mut failed = 0;
        for (id, codes) in people {
            if cached(id).await.is_some() {
                continue;
            }
            resources::yield_to_playback().await;
            // Rotate works on retry. A removed provider record must not block another match.
            if collect(id, &codes[attempt % codes.len()]).await.is_none() {
                failed += 1;
            }
            sleep(Duration::from_secs(6)).await;
        }
        if failed > 0 {
            tracing::warn!(failed, "演员头像待重试");
        }
        attempt = attempt.wrapping_add(1);
    }
}
