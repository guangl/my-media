use crate::infrastructure::db;
use diesel::{
    QueryableByName, sql_query,
    sql_types::{BigInt, Text},
};
use diesel_async::RunQueryDsl;
use engine::{Engine, Error, Snapshot};
use std::{
    sync::{
        RwLock,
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
    pub(crate) fn invalidate(&self) {
        *self.0.write().unwrap() = None;
        POSITION.store(0, Ordering::Relaxed);
        PROGRESS.store(0, Ordering::Relaxed);
    }

    pub async fn candidates(&self, pool: &db::Db, library: &str, q: &str) -> Option<Vec<String>> {
        if !(2..=96).contains(&q.chars().count()) {
            return None;
        }
        let snapshot = self.0.read().ok()?.clone()?;
        if state(pool).await.ok()?.watermark != snapshot.cursor {
            return None;
        }
        let aliases=sql_query("SELECT DISTINCT i.item_id::text AS data
            FROM mymedia.av_actress_alias a JOIN mymedia.av_actress_item i ON i.actress_id=a.actress_id
            JOIN mymedia.catalog_item c ON c.id=i.item_id
            WHERE lower(a.name)=lower($1) AND NOT c.removed AND ($2='' OR c.library_id=nullif($2,'')::uuid) ORDER BY data")
            .bind::<Text,_>(q).bind::<Text,_>(library)
            .load::<db::TextRow>(&mut db::connection(pool).await.ok()?).await.ok()?;
        let library = library.to_owned();
        let q = q.to_owned();
        let mut hits = tokio::task::spawn_blocking(move || snapshot.find(&library, &q))
            .await
            .ok()?
            .ok()??;
        for row in aliases {
            if !hits.contains(&row.data) {
                hits.push(row.data);
            }
        }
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
        coalesce(nullif(c.meta_title,''),c.series,'') AS title,
        coalesce(c.series,'') AS series,coalesce(c.external_id,'') AS external,
        concat_ws(' ',c.path,c.series,mymedia.search_terms(c.id),c.external_id,c.year,c.season,c.episode) AS other
        FROM latest LEFT JOIN mymedia.catalog_item c ON c.id=object_id AND NOT c.removed")
        .bind::<BigInt,_>(cursor).load(&mut c).await?)
}

pub(crate) async fn run(
    search: &Search,
    pool: &db::Db,
    busy: fn() -> bool,
    wake: &tokio::sync::Notify,
) -> Result<(), Error> {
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
        *search.0.write().unwrap() = Some(engine.snapshot());
        let changes = batch(pool, engine.cursor).await?;
        let idle = changes.is_empty();
        if !idle {
            engine = tokio::task::spawn_blocking(move || engine.apply(changes)).await??;
        }
        if let Err(e) = slots.advance(pool, &mut engine, &mut pending).await {
            PROGRESS.store(0, Ordering::Relaxed);
            tracing::warn!(error=%e, "rebuild failed; keeping active search index");
        }
        if busy() {
            tokio::time::sleep(Duration::from_secs(1)).await;
        } else if idle && pending.is_none() {
            // Filesystem rebuild requests and missed notifications still get polled.
            let _ = tokio::time::timeout(Duration::from_secs(5), wake.notified()).await;
        }
    }
}
