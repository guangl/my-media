use super::{FAILED, Input, Result, source};
use crate::infrastructure::db::{self, Database};
use diesel::{
    QueryableByName, deserialize,
    dsl::sql,
    pg::Pg,
    result::Error,
    row::NamedRow,
    select, sql_query,
    sql_types::{BigInt, Bool, Integer, Text},
};
use diesel_async::RunQueryDsl;
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use tokio::time::timeout;

#[cfg(test)]
#[path = "../../../tests/app/novels/sync/tests.rs"]
mod tests;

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

struct Job {
    id: String,
    token: String,
    link: String,
    links: String,
    body: String,
    reverse: bool,
    retry_offset: i32,
}

impl QueryableByName<Pg> for Job {
    fn build<'a>(row: &impl NamedRow<'a, Pg>) -> deserialize::Result<Self> {
        Ok(Self {
            id: NamedRow::get::<Text, _>(row, "id")?,
            token: NamedRow::get::<Text, _>(row, "token")?,
            link: NamedRow::get::<Text, _>(row, "link")?,
            links: NamedRow::get::<Text, _>(row, "links")?,
            body: NamedRow::get::<Text, _>(row, "body")?,
            reverse: NamedRow::get::<Bool, _>(row, "reverse")?,
            retry_offset: NamedRow::get::<Integer, _>(row, "retry_offset")?,
        })
    }
}

struct Existing {
    key: String,
    bytes: i64,
}

impl QueryableByName<Pg> for Existing {
    fn build<'a>(row: &impl NamedRow<'a, Pg>) -> deserialize::Result<Self> {
        Ok(Self {
            key: NamedRow::get::<Text, _>(row, "key")?,
            bytes: NamedRow::get::<BigInt, _>(row, "bytes")?,
        })
    }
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

fn validate_size(old: &[Existing], batch: source::Batch) -> Result<source::Batch> {
    let size = old.iter().map(|entry| entry.bytes).sum::<i64>()
        + batch
            .chapters
            .iter()
            .map(|entry| entry.body.len() as i64)
            .sum::<i64>();
    if size > 32 << 20 {
        Err("整本正文超过 32 MiB，已保留现有章节")
    } else {
        Ok(batch)
    }
}

fn complete(batch: &source::Batch) -> bool {
    batch.finished && !batch.more && batch.warning.is_none()
}

pub(super) async fn step(database: &Database) -> Result<Duration> {
    let mut c = database.conn().await.or(Err(FAILED))?;
    let jobs = sql_query(CLAIM).load::<Job>(&mut c).await.or(Err(FAILED))?;
    let Some(job) = jobs.into_iter().next() else {
        // A full batch can be due before the usual 30-second idle poll.
        // Respect active leases and use the database clock, just as CLAIM does.
        let seconds = select(sql::<BigInt>(
            "(SELECT least(30, greatest(1, ceil(extract(epoch FROM
                coalesce(min(greatest(next_check,lease_until))-now(), interval '30 seconds')))))::bigint
              FROM mymedia.novel_subscription WHERE enabled AND NOT finished)",
        ))
        .get_result::<i64>(&mut c)
        .await
        .or(Err(FAILED))?;
        return Ok(Duration::from_secs(seconds as u64));
    };
    let old = sql_query(EXISTING)
        .bind::<Text, _>(&job.id)
        .load::<Existing>(&mut c)
        .await
        .or(Err(FAILED))?;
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
    .and_then(|batch| validate_size(&old, batch));
    let mut c = database.conn().await.or(Err(FAILED))?;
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
                    complete(batch),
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
            if current == 0 {
                return Ok(());
            }
            if let Ok(batch) = result
                && changed
            {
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
        .or(Err(FAILED))?;
    Ok(Duration::from_secs(1))
}
