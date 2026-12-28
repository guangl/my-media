//! A completed transfer proves delivery, not that the library can play it.
//! Match only service-issued receipts, never names or container-specific paths.
use crate::db::{self, Db, TextRow};
use diesel::{
    result::Error,
    sql_query,
    sql_types::{Array, Text},
};
use diesel_async::{RunQueryDsl, SimpleAsyncConnection};
use readiness::{Evidence, pending};
use reqwest::{Client, redirect::Policy};
use serde_json::Value;
use std::{collections::HashMap, env, path::PathBuf, time::Duration};
use tokio::{
    sync::{Semaphore, SemaphorePermit, mpsc::Sender},
    task::spawn_blocking,
    time::timeout,
};

mod localization;
pub(crate) mod prepare;
mod readiness;
pub(crate) mod removal;
#[cfg(test)]
mod tests;

// Leave pool capacity for playback even during simultaneous dashboard polls.
static READS: Semaphore = Semaphore::const_new(1);
const READ_BUDGET: Duration = Duration::from_millis(250);
const QUEUE_BUDGET: Duration = Duration::from_millis(50);
const BATCH: usize = 256;

async fn exchange(action: &str, payload: Value) -> Option<Value> {
    let url = env::var("MYMEDIA_SUBSCRIPTIONS_URL").ok()?;
    let token = env::var("MYMEDIA_SUBSCRIPTIONS_TOKEN").ok()?;
    if token.len() < 16 {
        return None;
    }
    let client = Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .ok()?;
    let mut reply = client
        .post(format!("{}/api/{action}", url.trim_end_matches('/')))
        .bearer_auth(token)
        .json(&payload)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let mut bytes = vec![];
    while let Some(chunk) = reply.chunk().await.ok()? {
        if bytes.len() + chunk.len() > 16 * 1024 * 1024 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).ok()
}

struct Delivery {
    tag: String,
    prefix: String,
    kind: String,
    episode: Option<(u64, u64)>,
}

fn delivery(state: &Value, tag: &str, receipt: &Value) -> Option<Delivery> {
    let job = &state["jobs"][tag];
    if job["state"] != "完成" || job["tag"] != tag {
        return None;
    }
    let show = &state["shows"][job["key"].as_str()?];
    let kind = show["kind"].as_str()?;
    if job.get("kind").is_some_and(|value| value != kind) {
        return None;
    }
    let episode = match kind {
        "movie" | "av" => None,
        "series" => {
            let season = show["season"].as_u64()?;
            let number = job["n"].as_u64()?;
            if !(1..=999).contains(&season) || number == 0 {
                return None;
            }
            Some((season, number))
        }
        _ => return None,
    };
    let [device, inode, size, modified] = receipt.as_array()?.as_slice() else {
        return None;
    };
    let (device, inode, size, ns) = (
        device.as_u64()?,
        inode.as_u64()?,
        size.as_u64()?,
        modified.as_i64()?,
    );
    if inode == 0 || size == 0 {
        return None;
    }
    // Match the media::version stamp through mtime. Rename and linking can
    // change ctime without changing the file delivered by the downloader.
    let seconds = ns.div_euclid(1_000_000_000);
    let nanos = ns.rem_euclid(1_000_000_000);
    Some(Delivery {
        tag: tag.to_owned(),
        prefix: format!("{device}:{inode}:{size}:{seconds}:{nanos}:"),
        kind: kind.to_owned(),
        episode,
    })
}

async fn lookup(
    pool: &Db,
    jobs: &[Delivery],
    changes: Option<&Sender<PathBuf>>,
    permit: SemaphorePermit<'static>,
) -> db::Result<Vec<Vec<Evidence>>> {
    let mut conn = db::connection(pool).await?;
    // Only read a current schema with the fingerprint index. Database::conn
    // can tune worker limits at startup, which a status request must never do.
    let keys: Vec<_> = jobs.iter().map(|job| job.prefix.as_str()).collect();
    let rows = conn
        .build_transaction()
        .read_only()
        .run::<_, Error, _>(async |conn| {
            conn.batch_execute(
                "SET LOCAL lock_timeout='30ms'; SET LOCAL statement_timeout='150ms';
                 SELECT 'mymedia.catalog_subscription_identity'::regclass",
            )
            .await?;
            db::require_current(conn)
                .await
                .map_err(|_| Error::RollbackTransaction)?;
            sql_query(include_str!("readiness.sql"))
                .bind::<Array<Text>, _>(&keys)
                .load::<TextRow>(conn)
                .await
        })
        .await
        .map_err(db::offline)?;
    drop(conn);
    let count = jobs.len();
    let changes = changes.cloned();
    // Release the database connection before language detection. Keep the
    // permit with the worker even if the dashboard request times out.
    spawn_blocking(move || {
        let _permit = permit;
        let mut matches: Vec<Vec<Evidence>> = (0..count).map(|_| Vec::new()).collect();
        for row in rows {
            let evidence: Evidence = serde_json::from_str(&row.data).map_err(db::offline)?;
            matches[evidence.index].push(evidence);
        }
        for group in &mut matches {
            if let [item] = group.as_mut_slice() {
                item.verify_text();
                item.verify_file(changes.as_ref());
            }
        }
        Ok(matches)
    })
    .await
    .map_err(db::offline)?
}

fn latest(state: &Value, receipts: &Value) -> Vec<Delivery> {
    let mut jobs: Vec<_> = receipts
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(tag, proof)| delivery(state, tag, proof))
        .collect();
    if jobs.len() > BATCH {
        // History can be much longer than the recent transfers visible in the
        // dashboard. Never choose the batch by random downloader tag order.
        let at = |job: &Delivery| state["jobs"][&job.tag]["at"].as_f64().unwrap_or_default();
        jobs.select_nth_unstable_by(BATCH, |a, b| at(b).total_cmp(&at(a)));
        jobs.truncate(BATCH);
    }
    jobs
}

// Simultaneous clients can arrive within a few milliseconds of each other.
// Wait briefly for the same slot, charging that time to the original deadline.
async fn read_permit(reads: &Semaphore) -> Option<SemaphorePermit<'_>> {
    timeout(QUEUE_BUDGET, reads.acquire()).await.ok()?.ok()
}

pub(crate) async fn annotate(
    pool: &Db,
    changes: Option<&Sender<PathBuf>>,
    state: &mut Value,
    receipts: &Value,
) {
    prepare::annotate(state);
    let jobs = latest(state, receipts);
    if jobs.is_empty() {
        return;
    }
    let matches = timeout(READ_BUDGET, async {
        let permit = read_permit(&READS).await?;
        lookup(pool, &jobs, changes, permit).await.ok()
    })
    .await
    .ok()
    .flatten();
    apply(state, &jobs, matches.as_deref());
}

fn apply(state: &mut Value, jobs: &[Delivery], matches: Option<&[Vec<Evidence>]>) {
    let mut posters = HashMap::new();
    for (index, job) in jobs.iter().enumerate() {
        let result = match matches.map(|all| all[index].as_slice()) {
            None => pending("unavailable", "暂时无法核对媒体库"),
            Some([]) => pending("awaiting_catalog", "已交付，等待媒体库扫描确认"),
            Some([item]) => {
                if let Some(poster) = item.movie_poster(job)
                    && let Some(key) = state["jobs"][&job.tag]["key"].as_str()
                {
                    posters.insert(key.to_owned(), poster);
                }
                item.check(job)
            }
            Some(_) => pending("awaiting_catalog", "匹配到多个媒体条目，需核对"),
        };
        state["jobs"][&job.tag]["readiness"] = result;
    }
    if let Some(items) = state.get_mut("items").and_then(Value::as_array_mut) {
        for item in items {
            if let Some(poster) = item["id"].as_str().and_then(|key| posters.get(key)) {
                item["image"] = Value::String((*poster).to_owned());
            }
        }
    }
}
