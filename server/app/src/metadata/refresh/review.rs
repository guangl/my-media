//! A daily name review is independent of each movie's refresh interval.
//! Save evidence before publishing so a crash or a busy item can be replayed.
use super::super::endpoint;
use super::translation::enabled;
use crate::infrastructure::db::{self, Database, Result, ValueRow, offline};
use crate::library::actresses::{self, review_path, saved};
use diesel::{
    sql_query,
    sql_types::{BigInt, Nullable, Text},
};
use diesel_async::{AsyncConnection, RunQueryDsl};
use metadata_providers::av::credits::{CreditNames, Evidence};
use metadata_providers::transfer::Query;
use serde_json::Value;
use std::{
    io::{ErrorKind, Write},
    sync::Arc,
    time::Duration,
};
use tempfile::NamedTempFile;
use tokio::{fs, sync::watch};

const FIELDS: [&str; 6] = [
    "actors",
    "actresses",
    "directors",
    "title",
    "summary",
    "aliases",
];

async fn preserve(library: &str, text: String) -> Result<()> {
    let file = review_path(library);
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        let parent = file.parent().unwrap();
        std::fs::create_dir_all(parent)?;
        let mut temp = NamedTempFile::new_in(parent)?;
        temp.write_all(text.as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist(file)?;
        Ok(())
    })
    .await
    .map_err(offline)?
    .map_err(offline)
}

pub(super) async fn worker(database: Arc<Database>, mut shutdown: watch::Receiver<()>) {
    let mut delay = 10;
    loop {
        tokio::select! {
            _=shutdown.changed()=>return,
            _=tokio::time::sleep(Duration::from_secs(delay))=>{}
        }
        let Ok(pool) = database.ready().await else {
            delay = 60;
            continue;
        };
        tokio::select! {
            _=shutdown.changed()=>return,
            result=run(pool)=>{
                delay=match result {
                    Ok(true)=>86400,
                    Ok(false)=>3600,
                    Err(_)=>{
                        tracing::warn!("艺名复核未完成，稍后重试");
                        900
                    }
                };
            }
        }
    }
}

async fn run(pool: &db::Db) -> Result<bool> {
    let libraries = sql_query(
        "SELECT l.id,l.language FROM mymedia.library l
        WHERE NOT l.retired AND EXISTS(SELECT FROM mymedia.catalog_item c
        WHERE c.library_id=l.id AND NOT c.removed AND c.provider=$1)",
    )
    .bind::<Text, _>(CreditNames::PROVIDER)
    .load::<ValueRow>(&mut db::connection(pool).await?)
    .await
    .map_err(offline)?;
    let mut roster = None;
    let mut complete = true;
    for row in libraries {
        let (Some(id), Some(language)) = (row.data["id"].as_str(), row.data["language"].as_str())
        else {
            continue;
        };
        actresses::backfill(pool, id).await?;
        if !db::uuid(id)
            || !enabled("MYMEDIA_AUTO_TRANSLATE_LIBRARIES", id)
            || !CreditNames::enabled(CreditNames::PROVIDER, language)
        {
            continue;
        }
        let file = db::data()
            .join("config/credit-names")
            .join(format!("{id}.tsv"));
        let config = match fs::read_to_string(&file).await {
            Ok(text) if text.lines().any(|line| line.trim() == "# review") => text,
            Ok(_) => continue,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(offline(e)),
        };
        if roster.is_none() {
            let (found, ok) = endpoint()?
                .transfer(Query::Evidence)
                .await
                .map_err(offline)?;
            roster = Some(found);
            complete = ok;
        }
        if fs::read_to_string(file).await.map_err(offline)? != config {
            return Err(offline(()));
        }
        reconcile(pool, id, language, &config, roster.as_ref().unwrap()).await?;
    }
    Ok(complete)
}

async fn reconcile(
    pool: &db::Db,
    library: &str,
    language: &str,
    config: &str,
    roster: &Evidence,
) -> Result<()> {
    let previous = saved(library).await.map_err(offline)?;
    let mut rows = {
        let mut conn = db::connection(pool).await?;
        let mut rows = sql_query(
            "SELECT id,revision,locked FROM mymedia.catalog_item
            WHERE library_id=$1::uuid AND provider=$2 AND NOT removed ORDER BY id",
        )
        .bind::<Text, _>(library)
        .bind::<Text, _>(CreditNames::PROVIDER)
        .load::<ValueRow>(&mut conn)
        .await
        .map_err(offline)?;
        for chunk in rows.chunks_mut(200) {
            db::catalog::load(&mut conn, chunk).await.map_err(offline)?;
        }
        rows
    };
    let review = roster.review(
        config,
        &previous,
        rows.iter().map(|row| &row.data["fields"]),
    );
    let names = CreditNames::promotions(config, &review.evidence);
    if previous != review.evidence {
        preserve(library, review.evidence).await?;
    }
    let mut changes = Vec::new();
    for row in &mut rows {
        let locks: Vec<String> =
            serde_json::from_value(row.data["locked"].take()).map_err(offline)?;
        let mut fields = row.data["fields"].take();

        let before = fields.clone();
        names.reconcile(&mut fields, &locks, language);
        if fields != before {
            changes.push(Change {
                id: row.data["id"].as_str().unwrap().to_owned(),
                revision: row.data["revision"].as_i64().unwrap(),
                before,
                fields,
            });
        }
    }
    let updated = changes.len();
    if updated > 0 {
        let mut conn = db::connection(pool).await?;
        publish(&mut conn, library, language, &changes)
            .await
            .map_err(offline)?;
    }
    tracing::info!(
        confirmed = review.confirmed,
        pending = review.pending,
        updated,
        "艺名复核完成"
    );
    Ok(())
}

struct Change {
    id: String,
    revision: i64,
    before: Value,
    fields: Value,
}

async fn publish(
    conn: &mut db::Conn,
    library: &str,
    language: &str,
    changes: &[Change],
) -> diesel::QueryResult<()> {
    conn.transaction(async |conn|{
        for change in changes {
            let changed=|key:&str| {
                (change.before[key]!=change.fields[key]).then(||change.fields[key].as_str()).flatten()
            };
            let count=sql_query("UPDATE mymedia.catalog_item c SET
                meta_actors=coalesce($6,c.meta_actors),meta_actresses=coalesce($7,c.meta_actresses),
                meta_directors=coalesce($8,c.meta_directors),meta_title=coalesce($9,c.meta_title),
                meta_summary=coalesce($10,c.meta_summary),meta_aliases=coalesce($11,c.meta_aliases),
                revision=c.revision+1
                FROM mymedia.library l WHERE c.id=$1::uuid AND c.revision=$2 AND c.claim IS NULL
                AND NOT c.removed AND c.library_id=$3::uuid AND c.provider=$4
                AND l.id=c.library_id AND l.language=$5 AND NOT l.retired")
                .bind::<Text,_>(&change.id).bind::<BigInt,_>(change.revision)
                .bind::<Text,_>(library).bind::<Text,_>(CreditNames::PROVIDER).bind::<Text,_>(language)
                .bind::<Nullable<Text>,_>(changed("actors"))
                .bind::<Nullable<Text>,_>(changed("actresses"))
                .bind::<Nullable<Text>,_>(changed("directors"))
                .bind::<Nullable<Text>,_>(changed("title"))
                .bind::<Nullable<Text>,_>(changed("summary"))
                .bind::<Nullable<Text>,_>(changed("aliases"))
                .execute(conn).await?;
            if count!=1{return Err(diesel::result::Error::RollbackTransaction);}
            for key in FIELDS {
                let Some(value)=changed(key) else{continue};
                let source=change.fields["_machineSource"][key].as_str()
                    .ok_or(diesel::result::Error::RollbackTransaction)?;
                sql_query("INSERT INTO mymedia.catalog_translation(item_id,field,source_text,translated,target_language)
                    VALUES($1::uuid,$2,$3,$4,$5) ON CONFLICT(item_id,field) DO UPDATE SET
                    source_text=excluded.source_text,translated=excluded.translated,target_language=excluded.target_language")
                    .bind::<Text,_>(&change.id).bind::<Text,_>(key).bind::<Text,_>(source)
                    .bind::<Text,_>(value).bind::<Text,_>(language).execute(conn).await?;
            }
        }
        let ids=changes.iter().map(|change|change.id.as_str()).collect::<Vec<_>>();
        actresses::relink(conn,&ids,&Value::Null).await?;
        Ok(())
    }).await
}

#[cfg(test)]
#[path = "../../../../tests/app/metadata/refresh/review/tests.rs"]
mod tests;
