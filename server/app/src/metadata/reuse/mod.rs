// Never keep request text or credentials in cache keys.
use crate::db;
use crate::db::TextRow;
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use serde_json::Value;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

pub(super) fn digest(parts: &[&[u8]]) -> blake3::Hash {
    let mut h = blake3::Hasher::new();
    for part in parts {
        h.update(&(part.len() as u64).to_le_bytes());
        h.update(part);
    }
    h.finalize()
}

struct Entry {
    key: blake3::Hash,
    saved: Instant,
    text: Option<String>,
}

// Bound both retained response bytes and the number of concurrent fills.
// Waiting on the same key never holds a database connection.
static BUCKETS: [Mutex<VecDeque<Entry>>; 128] = [const { Mutex::const_new(VecDeque::new()) }; 128];

// HTTP success alone does not mean a provider returned usable data. Recognize
// error envelopes before caching them, including a previously persisted result.
pub(super) fn api_error(value: &Value) -> bool {
    value["success"] == false
        || value
            .get("error")
            .is_some_and(|error| !error.is_null() && error != false && error != 0 && error != "")
        || value["errors"]
            .as_array()
            .is_some_and(|rows| !rows.is_empty())
        || value["status"]
            .as_u64()
            .is_some_and(|s| (400..600).contains(&s))
}

pub(super) async fn recent<E>(
    key: blake3::Hash,
    fetch: impl Future<Output = Result<Option<String>, E>>,
) -> Result<Option<String>, E> {
    let mut bucket = BUCKETS[key.as_bytes()[0] as usize % BUCKETS.len()]
        .lock()
        .await;
    bucket.retain(|entry| {
        entry.saved.elapsed() < Duration::from_secs(if entry.text.is_some() { 180 } else { 60 })
    });
    if let Some(entry) = bucket.iter().find(|entry| entry.key == key) {
        return Ok(entry.text.clone());
    }
    let text = fetch.await?;
    let size = |v: &Option<String>| v.as_ref().map_or(0, String::len);
    if text.as_ref().is_none_or(|body| {
        body.len() <= 512 * 1024
            && serde_json::from_str::<Value>(body)
                .is_ok_and(|v| v.is_array() || v.is_object() && !api_error(&v))
    }) {
        while bucket.len() >= 32
            || bucket.iter().map(|e| size(&e.text)).sum::<usize>() + size(&text) > 512 * 1024
        {
            bucket.pop_front();
        }
        bucket.push_back(Entry {
            key,
            saved: Instant::now(),
            text: text.clone(),
        });
    }
    Ok(text)
}

pub(super) async fn read(pool: &db::Db, key: blake3::Hash) -> Option<Value> {
    let row = sql_query(
        "SELECT payload AS data FROM mymedia.metadata_response WHERE digest=$1 AND expires>now()",
    )
    .bind::<Text, _>(key.to_hex().to_string())
    .get_result::<TextRow>(&mut db::connection(pool).await.ok()?)
    .await
    .ok()?;
    serde_json::from_str(&row.data).ok()
}

pub(super) async fn write(pool: &db::Db, key: blake3::Hash, value: &Value) {
    let payload = value.to_string();
    if (value.is_object() || value.is_array())
        && payload.len() <= 512 * 1024
        && let Ok(mut conn) = db::connection(pool).await
    {
        let _ = sql_query("WITH expired AS (
            DELETE FROM mymedia.metadata_response WHERE digest IN
            (SELECT digest FROM mymedia.metadata_response WHERE expires<=now() AND digest<>$1 ORDER BY expires LIMIT 32))
            INSERT INTO mymedia.metadata_response(digest,payload,expires) VALUES($1,$2,now()+interval '12 hours')
            ON CONFLICT(digest) DO UPDATE SET payload=excluded.payload,expires=excluded.expires")
            .bind::<Text,_>(key.to_hex().to_string()).bind::<Text,_>(payload).execute(&mut conn).await;
    }
}

#[cfg(test)]
mod tests;
