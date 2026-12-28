//! Schedule bulk imports and publish each complete mapping snapshot atomically.
use crate::infrastructure::db::{self, Database, TextRow};
use diesel::{
    sql_query,
    sql_types::{Bool, Integer, Nullable, Text},
};
use diesel_async::{AsyncConnection, RunQueryDsl, SimpleAsyncConnection};
use metadata_providers::mapping::{self, Snapshot};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

pub(crate) mod archive;
mod ratings;

type Result<T> = std::result::Result<T, &'static str>;

async fn stage(
    c: &mut db::Conn,
    input: &str,
    count: i32,
    episode: bool,
) -> diesel::QueryResult<()> {
    let objects: Vec<Value> = serde_json::from_str(input)
        .map_err(|e| diesel::result::Error::DeserializationError(e.into()))?;
    if objects.len() != count as usize {
        return Err(diesel::result::Error::RollbackTransaction);
    }
    for batch in objects.chunks(500) {
        let mut parents = Vec::new();
        let mut targets = Vec::new();
        let mut properties = Vec::new();
        for row in batch {
            let id = &row[if episode {
                "bangumi_episode"
            } else {
                "bangumi"
            }];
            parents.push(if episode {
                json!([id, row["bangumi"]])
            } else {
                json!([id])
            });
            let values = row["targets"]
                .as_array()
                .filter(|v| !v.is_empty())
                .ok_or(diesel::result::Error::RollbackTransaction)?;
            for (i, v) in values.iter().enumerate() {
                let mut extra = v.clone();
                extra
                    .as_object_mut()
                    .unwrap()
                    .retain(|k, _| !matches!(k.as_str(), "type" | "id" | "season" | "episode"));
                targets.push(json!([
                    id,
                    i + 1,
                    v["type"],
                    v["id"],
                    v["season"],
                    v["episode"]
                ]));
                db::properties(&mut properties, &[id.clone(), json!(i + 1)], &extra);
            }
        }
        if episode {
            db::insert(
                c,
                "INSERT INTO new_episode(bangumi_episode,bangumi)",
                &["integer", "integer"],
                &parents,
            )
            .await?;
        } else {
            db::insert(
                c,
                "INSERT INTO new_subject(bangumi)",
                &["integer"],
                &parents,
            )
            .await?;
        }
        let sql = if episode {
            "INSERT INTO new_episode_target(bangumi_episode,position,kind,tmdb_id,season,episode)"
        } else {
            "INSERT INTO new_subject_target(bangumi,position,kind,tmdb_id,season,episode)"
        };
        db::insert(
            c,
            sql,
            &[
                "integer", "integer", "text", "integer", "integer", "integer",
            ],
            &targets,
        )
        .await?;
        let sql = if episode {
            "INSERT INTO new_episode_property(bangumi_episode,position,ordinal,path,kind,string_value,number_value,boolean_value)"
        } else {
            "INSERT INTO new_subject_property(bangumi,position,ordinal,path,kind,string_value,number_value,boolean_value)"
        };
        db::insert(
            c,
            sql,
            &[
                "integer", "integer", "integer", "text[]", "text", "text", "numeric", "boolean",
            ],
            &properties,
        )
        .await?;
    }
    Ok(())
}

async fn sync(pool: &db::Db) -> Result<()> {
    let current=sql_query("SELECT coalesce((SELECT revision FROM mymedia.anime_mapping_release WHERE singleton),'') AS data")
        .get_result::<TextRow>(&mut *db::connection(pool).await.map_err(|_|"pool")?).await.map_err(|_|"read revision")?;
    let Some(Snapshot {
        revision: id,
        generated_at,
        subjects,
        episodes,
    }) = mapping::snapshot(&current.data).await?
    else {
        return Ok(());
    };
    let mut conn = db::connection(pool).await.map_err(|_| "pool")?;
    let changed=conn.transaction::<_,diesel::result::Error,_>(async |c|{
        c.batch_execute("SET LOCAL lock_timeout='5s'; SET LOCAL statement_timeout='120s'; SELECT pg_advisory_xact_lock(484917310)").await?;
        let n=sql_query("INSERT INTO mymedia.anime_mapping_release AS r(revision,generated_at,subjects,episodes)
            VALUES ($1, $2::timestamptz, $3, $4)
            ON CONFLICT(singleton) DO UPDATE SET revision=excluded.revision,generated_at=excluded.generated_at,subjects=excluded.subjects,episodes=excluded.episodes,synced_at=now()
            WHERE r.generated_at<excluded.generated_at AND r.revision<>excluded.revision")
            .bind::<Text,_>(&id).bind::<Text,_>(generated_at)
            .bind::<Integer,_>(subjects.count).bind::<Integer,_>(episodes.count).execute(c).await?;
        if n==0{return Ok(false);}
        // Readers see one complete release. Failed validation rolls back the revision too.
        c.batch_execute("CREATE TEMP TABLE new_subject_property (LIKE mymedia.subject_target_property) ON COMMIT DROP;
            CREATE TEMP TABLE new_episode_property (LIKE mymedia.episode_target_property) ON COMMIT DROP;
            CREATE TEMP TABLE new_subject (LIKE mymedia.anime_subject INCLUDING CONSTRAINTS) ON COMMIT DROP;
            CREATE TEMP TABLE new_episode (LIKE mymedia.anime_episode INCLUDING CONSTRAINTS) ON COMMIT DROP;
            CREATE TEMP TABLE new_subject_target (LIKE mymedia.subject_target INCLUDING DEFAULTS INCLUDING CONSTRAINTS) ON COMMIT DROP;
            CREATE TEMP TABLE new_episode_target (LIKE mymedia.episode_target INCLUDING DEFAULTS INCLUDING CONSTRAINTS) ON COMMIT DROP").await?;
        stage(c,&subjects.json,subjects.count,false).await?;
        stage(c,&episodes.json,episodes.count,true).await?;
        c.batch_execute(&db::projection::render(include_str!("apply.sql"))).await?;
        Ok(true)
    }).await.map_err(|e|{tracing::warn!(%e,"anime mapping transaction rolled back");"snapshot import"})?;
    if changed {
        tracing::info!(revision = id, "anime mapping synchronized");
    }
    Ok(())
}

pub(crate) async fn monitor(database: Arc<Database>) {
    if std::env::var("MYMEDIA_ANIME_SYNC").as_deref() == Ok("0") {
        return;
    }
    let mut first = true;
    loop {
        if let Ok(pool) = database.ready().await
            && let Ok(mut conn) = db::connection(pool).await
        {
            let due=sql_query("UPDATE mymedia.maintenance SET sync_due=now()+interval '15 minutes' WHERE sync_due<=now() OR $1::boolean")
                .bind::<Text,_>(first.to_string()).execute(&mut conn).await;
            drop(conn);
            if matches!(due, Ok(1)) {
                first = false;
                let result = sync(pool).await;
                if let Err(reason) = result {
                    tracing::warn!(reason, "anime mapping sync failed; retry in 15 minutes");
                }
                record(pool, mapping::Feed::Anime, result).await;
            }
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
}

async fn record(pool: &db::Db, feed: mapping::Feed, result: Result<()>) {
    let Ok(mut conn) = db::connection(pool).await else {
        return;
    };
    let (name, with_revision, sync_days, rating_days) = feed.schedule(result.is_ok());
    if sql_query("WITH history AS (INSERT INTO mymedia.sync_log(source,result,revision)
        SELECT $1,$2,CASE WHEN $3 THEN (SELECT revision FROM mymedia.anime_mapping_release) END)
        UPDATE mymedia.maintenance SET
        sync_due=CASE WHEN sync_due>now() THEN coalesce(now()+make_interval(days=>$4),sync_due) ELSE sync_due END,
        ratings_due=CASE WHEN ratings_due>now() THEN coalesce(now()+make_interval(days=>$5),ratings_due) ELSE ratings_due END")
        .bind::<Text,_>(name).bind::<Text,_>(result.err().unwrap_or("成功"))
        .bind::<Bool,_>(with_revision).bind::<Nullable<Integer>,_>(sync_days).bind::<Nullable<Integer>,_>(rating_days)
        .execute(&mut conn).await.is_err(){tracing::warn!("sync log unavailable");}
}
pub(crate) async fn imdb(database: Arc<Database>) {
    if std::env::var("MYMEDIA_IMDB_SYNC").as_deref() == Ok("0") {
        return;
    }
    loop {
        if let Ok(pool) = database.ready().await
            && let Ok(mut conn) = db::connection(pool).await
        {
            let due=sql_query(crate::infrastructure::db::projection::render("UPDATE mymedia.maintenance SET ratings_due=now()+interval '1 hour' WHERE ratings_due<=now() AND EXISTS (SELECT FROM mymedia.catalog_identifier x JOIN mymedia.catalog_item c ON c.id=x.item_id WHERE NOT c.removed AND x.provider=@{ratings} AND x.external_id ~ @{rating_id})")).execute(&mut conn).await;
            drop(conn);
            if matches!(due, Ok(1)) {
                record(pool, mapping::Feed::Ratings, ratings::refresh(pool).await).await;
            }
        }
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
}
