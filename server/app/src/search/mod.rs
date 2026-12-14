use crate::{System, db, playback};
use diesel::{
    QueryableByName, sql_query,
    sql_types::{BigInt, Text},
};
use diesel_async::RunQueryDsl;
use engine::{Engine, Error, Snapshot};
use std::{
    sync::{
        Arc, RwLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

pub(crate) use rebuild::{COMPLETED, PROGRESS};

mod engine;
mod ranking;
mod rebuild;
mod text;

pub(crate) fn folded_query(query: &str) -> String {
    text::fold(&query.to_lowercase())
}

pub static POSITION: AtomicU64 = AtomicU64::new(0);
pub static QUERIES: AtomicU64 = AtomicU64::new(0);
#[derive(Default)]
pub struct Search(RwLock<Option<Snapshot>>);

#[derive(QueryableByName)]
struct Change {
    #[diesel(sql_type=BigInt)]
    seq: i64,
    #[diesel(sql_type=Text)]
    id: String,
    #[diesel(sql_type=Text)]
    library: String,
    #[diesel(sql_type=Text)]
    title: String,
    #[diesel(sql_type=Text)]
    series: String,
    #[diesel(sql_type=Text)]
    external: String,
    #[diesel(sql_type=Text)]
    other: String,
}

#[derive(QueryableByName)]
struct State {
    #[diesel(sql_type=BigInt)]
    watermark: i64,
    #[diesel(sql_type=Text)]
    origin: String,
}

async fn state(pool: &db::Db) -> Result<State, Error> {
    Ok(sql_query(
        "SELECT CASE WHEN EXISTS(SELECT FROM mymedia.outbox WHERE published IS NULL)
        THEN -1::bigint ELSE watermark END AS watermark,
        COALESCE((SELECT event_id::text FROM mymedia.outbox WHERE published=1),'') AS origin
        FROM mymedia.publish_state WHERE singleton",
    )
    .get_result(&mut db::connection(pool).await?)
    .await?)
}

impl Search {
    pub async fn candidates(&self, pool: &db::Db, library: &str, q: &str) -> Option<Vec<String>> {
        if !(2..=96).contains(&q.chars().count()) {
            return None;
        }
        let snapshot = self.0.read().ok()?.clone()?;
        if state(pool).await.ok()?.watermark != snapshot.cursor {
            return None;
        }
        let library = library.to_owned();
        let q = q.to_owned();
        let hits = tokio::task::spawn_blocking(move || snapshot.find(&library, &q))
            .await
            .ok()?
            .ok()??;
        QUERIES.fetch_add(1, Ordering::Relaxed);
        Some(hits)
    }
}

async fn batch(pool: &db::Db, cursor: i64) -> Result<Vec<Change>, Error> {
    let mut c = db::connection(pool).await?;
    sql_query(
        "SELECT mymedia.publish_batch(1000) WHERE EXISTS
        (SELECT FROM mymedia.outbox WHERE published IS NULL)",
    )
    .execute(&mut c)
    .await?;
    Ok(sql_query("WITH events AS (
        SELECT object_id,published FROM mymedia.outbox WHERE published>$1 ORDER BY published LIMIT 1000
    ), latest AS (
        SELECT object_id,max(published) AS seq FROM events GROUP BY object_id
    ) SELECT seq,object_id::text AS id,coalesce(c.library_id::text,'') AS library,
        coalesce(nullif(c.fields->>'title',''),c.series,'') AS title,
        coalesce(c.series,'') AS series,coalesce(c.external_id,'') AS external,
        concat_ws(' ',c.path,c.series,c.fields::text,c.external_id,c.year,c.season,c.episode) AS other
        FROM latest LEFT JOIN mymedia.catalog c ON c.id=object_id AND NOT c.removed")
        .bind::<BigInt,_>(cursor).load(&mut c).await?)
}

async fn run(system: &System, pool: &db::Db) -> Result<(), Error> {
    let initial = state(pool).await?;
    if initial.origin.is_empty() {
        batch(pool, 0).await?;
        return Ok(());
    }
    let (mut slots, mut engine) =
        tokio::task::spawn_blocking(move || rebuild::Slots::open(&initial.origin)).await??;
    let mut pending = None;
    loop {
        POSITION.store(engine.cursor as u64, Ordering::Relaxed);
        *system.search.0.write().unwrap() = Some(engine.snapshot());
        let changes = batch(pool, engine.cursor).await?;
        let idle = changes.is_empty();
        if !idle {
            engine = tokio::task::spawn_blocking(move || engine.apply(changes)).await??;
        }
        if let Err(e) = slots.advance(pool, &mut engine, &mut pending).await {
            PROGRESS.store(0, Ordering::Relaxed);
            tracing::warn!(error=%e, "rebuild failed; keeping active search index");
        }
        if (idle && pending.is_none()) || playback::active() {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
}

pub async fn worker(system: Arc<System>) {
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if let Ok(pool) = system.ready().await
            && let Err(e) = run(&system, pool).await
        {
            tracing::warn!(error=%e,"search index unavailable; using database search");
            *system.search.0.write().unwrap() = None;
            POSITION.store(0, Ordering::Relaxed);
            PROGRESS.store(0, Ordering::Relaxed);
            tokio::time::sleep(Duration::from_secs(4)).await;
        }
    }
}
