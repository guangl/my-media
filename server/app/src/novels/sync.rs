use super::{FAILED, Input, Result, source};
use crate::infrastructure::db::{self, Database};
use diesel::{
    QueryableByName,
    result::Error,
    sql_query,
    sql_types::{BigInt, Bool, Integer, Text},
};
use diesel_async::RunQueryDsl;
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use tokio::time::timeout;

const CLAIM: &str = "UPDATE mymedia.novel_subscription SET lease=gen_random_uuid(),lease_until=now()+interval '3 minutes'
        WHERE id=(SELECT id FROM mymedia.novel_subscription WHERE enabled AND NOT finished AND next_check<=now()
        AND (lease_until IS NULL OR lease_until<=now()) ORDER BY next_check,id LIMIT 1 FOR UPDATE SKIP LOCKED)
        RETURNING id::text,lease::text AS token,source_url AS link,links_selector AS links,body_selector AS body,reverse_order AS reverse,retry_offset";

const EXISTING: &str = "SELECT source_key AS key,octet_length(body)::bigint AS bytes FROM mymedia.novel_chapter WHERE book_id=$1::uuid ORDER BY position";

const COMPLETE: &str = "UPDATE mymedia.novel_subscription SET checked_at=now(),next_check=now()+$3::integer*interval '1 second',
            lease=NULL,lease_until=NULL,finished=$4,last_error=$5,revision=revision+$6::integer,retry_offset=$7
            WHERE id=$1::uuid AND lease=$2::uuid AND enabled AND NOT finished";

const MOVE: &str = "UPDATE mymedia.novel_chapter c SET position=v.pos
                FROM (VALUES ($1::uuid, $2::text, $3::integer)) v(book,source,pos)
                WHERE c.book_id=v.book AND c.source_key=v.source";

const INSERT: &str = "INSERT INTO mymedia.novel_chapter(book_id,source_key,position,title,body)";

#[derive(QueryableByName)]
struct Job {
    #[diesel(sql_type=Text)]
    id: String,
    #[diesel(sql_type=Text)]
    token: String,
    #[diesel(sql_type=Text)]
    link: String,
    #[diesel(sql_type=Text)]
    links: String,
    #[diesel(sql_type=Text)]
    body: String,
    #[diesel(sql_type=Bool)]
    reverse: bool,
    #[diesel(sql_type=Integer)]
    retry_offset: i32,
}

#[derive(QueryableByName)]
struct Existing {
    #[diesel(sql_type=Text)]
    key: String,
    #[diesel(sql_type=BigInt)]
    bytes: i64,
}

// Insert historical gaps before their next known neighbour without removing
// or reordering chapters no longer advertised by a rolling feed.
fn merge(old: &[Existing], batch: &source::Batch) -> Vec<String> {
    let known: HashSet<_> = old.iter().map(|e| e.key.as_str()).collect();
    let new: HashSet<_> = batch.chapters.iter().map(|e| e.id.as_str()).collect();
    let mut before = HashMap::new();
    let mut pending = vec![];
    for key in &batch.order {
        if new.contains(key.as_str()) {
            pending.push(key.clone());
        } else if known.contains(key.as_str()) && !pending.is_empty() {
            before.insert(key, std::mem::take(&mut pending));
        }
    }
    let mut out = vec![];
    for e in old {
        if let Some(add) = before.remove(&e.key) {
            out.extend(add);
        }
        out.push(e.key.clone());
    }
    out.extend(pending);
    out
}

pub(super) async fn step(database: &Database) -> Result<bool> {
    let mut c = database.conn().await.map_err(|_| FAILED)?;
    let jobs = sql_query(CLAIM)
        .load::<Job>(&mut c)
        .await
        .map_err(|_| FAILED)?;
    let Some(job) = jobs.into_iter().next() else {
        return Ok(false);
    };
    let old = sql_query(EXISTING)
        .bind::<Text, _>(&job.id)
        .load::<Existing>(&mut c)
        .await
        .map_err(|_| FAILED)?;
    drop(c);
    let input = Input {
        link: job.link,
        links: job.links,
        body: job.body,
        reverse: job.reverse,
        ..Input::default()
    };
    let known = old.iter().map(|e| e.key.clone()).collect();
    let result = timeout(
        Duration::from_secs(90),
        source::fetch(input, known, job.retry_offset as usize),
    )
    .await
    .unwrap_or(Err("书源请求超时，稍后重试"))
    .and_then(|batch| {
        let size = old.iter().map(|e| e.bytes).sum::<i64>()
            + batch
                .chapters
                .iter()
                .map(|e| e.body.len() as i64)
                .sum::<i64>();
        if size > 32 << 20 {
            Err("整本正文超过 32 MiB，已保留现有章节")
        } else {
            Ok(batch)
        }
    });
    let mut c = database.conn().await.map_err(|_| FAILED)?;
    c.build_transaction()
        .run::<_, Error, _>(async |conn| {
            let (reason, delay, finished, changed) = match &result {
                Err(e) => (*e, 600, false, false),
                Ok(batch) => (
                    batch.warning.unwrap_or(""),
                    if batch.more && !batch.chapters.is_empty() {
                        3
                    } else if batch.warning.is_some() {
                        600
                    } else {
                        1800
                    },
                    batch.finished && !batch.more && batch.warning.is_none(),
                    !batch.chapters.is_empty(),
                ),
            };
            let offset = result
                .as_ref()
                .map_or(job.retry_offset, |batch| batch.offset as i32);
            let current = sql_query(COMPLETE)
                .bind::<Text, _>(&job.id)
                .bind::<Text, _>(&job.token)
                .bind::<Integer, _>(delay)
                .bind::<Bool, _>(finished)
                .bind::<Text, _>(reason)
                .bind::<Integer, _>(i32::from(changed))
                .bind::<Integer, _>(offset)
                .execute(conn)
                .await?;
            if current == 0 || !changed {
                return Ok(());
            }
            if let Ok(batch) = result {
                let order = merge(&old, &batch);
                let indices: HashMap<_, _> = order
                    .iter()
                    .enumerate()
                    .map(|(i, key)| (key, i + 1))
                    .collect();
                let moves = old
                    .iter()
                    .enumerate()
                    .filter(|(i, e)| indices[&e.key] != i + 1)
                    .map(|(_, e)| json!([job.id, e.key, indices[&e.key]]))
                    .collect::<Vec<_>>();
                db::execute_batches(conn, MOVE, &["uuid", "text", "integer"], &moves).await?;
                let rows = batch
                    .chapters
                    .iter()
                    .map(|e| json!([job.id, e.id, indices[&e.id], e.title, e.body]))
                    .collect::<Vec<_>>();
                db::insert(
                    conn,
                    INSERT,
                    &["uuid", "text", "integer", "text", "text"],
                    &rows,
                )
                .await?;
            }
            Ok(())
        })
        .await
        .map_err(|_| FAILED)?;
    Ok(true)
}
