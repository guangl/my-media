//! Schedule bulk imports and publish each complete mapping snapshot atomically.
use crate::infrastructure::db::{self, Database, TextRow};
use diesel::{
    sql_query,
    sql_types::{Bool, Integer, Nullable, Text},
};
use diesel_async::RunQueryDsl;
use metadata_providers::{
    mapping::{self, Snapshot},
    transfer::Query,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) mod archive;
mod ratings;
mod stage;

type Result<T> = std::result::Result<T, &'static str>;

type ImportResult<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

async fn publish(database: &Database, snapshot: Snapshot, started: Instant) -> ImportResult<()> {
    let received = Instant::now();
    let Snapshot {
        revision,
        generated_at,
        subjects,
        episodes,
    } = snapshot;
    let mut client = database.copy_connection().await?;
    let start = Instant::now();
    let tx = client.transaction().await?;
    tx.batch_execute(
        "SET LOCAL lock_timeout='5s';
         SET LOCAL statement_timeout='120s';
         SELECT pg_advisory_xact_lock(484917310)",
    )
    .await?;
    let changed = tx.execute(
        "INSERT INTO mymedia.anime_mapping_release AS r(revision,generated_at,subjects,episodes)
         VALUES ($1, $2::text::timestamptz, $3, $4)
         ON CONFLICT(singleton) DO UPDATE SET revision=excluded.revision,generated_at=excluded.generated_at,
             subjects=excluded.subjects,episodes=excluded.episodes,synced_at=now()
         WHERE r.generated_at<excluded.generated_at AND r.revision<>excluded.revision",
        &[&revision, &generated_at, &subjects.count, &episodes.count],
    ).await?;
    if changed == 0 {
        tx.rollback().await?;
        return Ok(());
    }
    // Readers see one complete release. Dropping the transaction on any error
    // rolls back the revision, the mapping and the local refresh schedule.
    tx.batch_execute(
        "CREATE TEMP TABLE new_subject_target (LIKE mymedia.subject_target INCLUDING CONSTRAINTS) ON COMMIT DROP;
         CREATE TEMP TABLE new_episode_target (LIKE mymedia.episode_target INCLUDING CONSTRAINTS, bangumi integer NOT NULL) ON COMMIT DROP;
         CREATE TEMP VIEW new_subject AS SELECT bangumi FROM new_subject_target WHERE position=1;
         CREATE TEMP VIEW new_episode AS SELECT bangumi_episode,bangumi FROM new_episode_target WHERE position=1;
         CREATE TEMP TABLE new_subject_property ON COMMIT DROP AS
            SELECT bangumi,position,ordinal,path,kind,string_value,number_value::text,boolean_value
            FROM mymedia.subject_target_property WITH NO DATA;
         CREATE TEMP TABLE new_episode_property ON COMMIT DROP AS
            SELECT bangumi_episode,position,ordinal,path,kind,string_value,number_value::text,boolean_value
            FROM mymedia.episode_target_property WITH NO DATA"
    ).await?;
    let staging = Instant::now();
    stage::load(&tx, subjects.rows, false).await?;
    let episode_start = Instant::now();
    stage::load(&tx, episodes.rows, true).await?;
    let apply = Instant::now();
    tx.batch_execute(&db::projection::render(include_str!("apply.sql")))
        .await?;
    let commit = Instant::now();
    tx.commit().await?;
    tracing::info!(
        revision,
        subjects = subjects.count,
        episodes = episodes.count,
        source_ms = (received - started).as_millis(),
        connect_ms = (start - received).as_millis(),
        setup_ms = (staging - start).as_millis(),
        subjects_ms = (episode_start - staging).as_millis(),
        episodes_ms = (apply - episode_start).as_millis(),
        apply_ms = (commit - apply).as_millis(),
        commit_ms = commit.elapsed().as_millis(),
        transaction_ms = start.elapsed().as_millis(),
        total_ms = started.elapsed().as_millis(),
        "anime mapping synchronized"
    );
    Ok(())
}

async fn sync(database: &Database, pool: &db::Db) -> Result<()> {
    let current = sql_query("SELECT coalesce((SELECT revision FROM mymedia.anime_mapping_release WHERE singleton),'') AS data")
        .get_result::<TextRow>(&mut *db::connection(pool).await.map_err(|_| "pool")?)
        .await.map_err(|_| "read revision")?;
    let started = Instant::now();
    if let Some(snapshot) = super::endpoint()
        .map_err(|_| "元数据服务不可用")?
        .transfer(Query::Snapshot(current.data))
        .await?
    {
        publish(database, snapshot, started)
            .await
            .map_err(|error| {
                tracing::warn!(%error, "anime mapping transaction rolled back");
                "snapshot import"
            })?;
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
                let result = sync(&database, pool).await;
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
