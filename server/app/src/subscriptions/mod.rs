//! A completed transfer proves delivery, not that the library can play it.
//! Match only service-issued receipts, never names or container-specific paths.
use crate::infrastructure::db::{self, Db, ValueRow};
use diesel::result::Error;
use diesel_async::{RunQueryDsl, SimpleAsyncConnection};
use mymedia_acquisition::Acquisition;
use readiness::{Evidence, Verify};
use reqwest::StatusCode;
use serde_json::Value;
use std::{path::PathBuf, sync::Arc, time::Duration};
use subscription_core::readiness::{self as policy, Delivery};
#[cfg(test)]
use subscription_core::readiness::{BATCH, delivery};
use tokio::{
    sync::{Semaphore, SemaphorePermit, mpsc::Sender},
    task::spawn_blocking,
    time::timeout,
};

pub(crate) mod collections;
pub(crate) mod host;
pub(crate) mod quality;
mod readiness;
pub(crate) mod removal;
#[cfg(test)]
#[path = "../../../tests/app/subscriptions/tests.rs"]
mod tests;

// Leave pool capacity for playback even during simultaneous dashboard polls.
static READS: Semaphore = Semaphore::const_new(1);
const READ_BUDGET: Duration = Duration::from_millis(250);
const QUEUE_BUDGET: Duration = Duration::from_millis(50);

// Keep dashboard reads independent of slow provider calls and filesystem writes.
// Keep the permit in the blocking closure even if the HTTP client disconnects.
static SNAPSHOTS: Semaphore = Semaphore::const_new(4);
static COMMANDS: Semaphore = Semaphore::const_new(8);

pub(crate) async fn exchange(action: &str, payload: Value) -> Option<Value> {
    execute(host::local()?, action, payload, Duration::from_secs(10))
        .await
        .ok()
}

async fn bounded<T: Send + 'static>(
    slots: &'static Semaphore,
    budget: Duration,
    work: impl FnOnce() -> Result<T, &'static str> + Send + 'static,
) -> Result<T, (StatusCode, String)> {
    let permit = timeout(QUEUE_BUDGET, slots.acquire())
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or_else(|| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "订阅任务繁忙，请稍后重试".to_owned(),
            )
        })?;
    let worker = spawn_blocking(move || {
        let _permit = permit;
        work()
    });
    timeout(budget, worker)
        .await
        .map_err(|_| {
            (
                StatusCode::GATEWAY_TIMEOUT,
                "订阅操作超时，请核对任务状态".to_owned(),
            )
        })?
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "订阅执行失败".to_owned()))?
        .map_err(|reason| (StatusCode::BAD_REQUEST, reason.to_owned()))
}

pub(crate) async fn execute(
    owner: &Arc<Acquisition>,
    action: &str,
    payload: Value,
    budget: Duration,
) -> Result<Value, (StatusCode, String)> {
    if !payload.is_object() {
        return Err((StatusCode::BAD_REQUEST, "订阅参数必须为对象".into()));
    }
    let slots = match action {
        "state" | "savedDetails" => &SNAPSHOTS,
        _ => &COMMANDS,
    };
    let service = owner.clone();
    let action = action.to_owned();
    bounded(slots, budget, move || {
        if action == "savedDetails" {
            Ok(service.saved_details(&payload).unwrap_or(Value::Null))
        } else {
            service.command(&action, &payload)
        }
    })
    .await
}

async fn lookup(
    pool: &Db,
    jobs: &[Delivery],
    changes: Option<&Sender<PathBuf>>,
    permit: SemaphorePermit<'static>,
    anime: Vec<bool>,
) -> db::Result<Vec<Vec<Evidence>>> {
    let mut conn = db::connection(pool).await?;
    // Only read a current schema with the fingerprint index. Database::conn
    // can tune worker limits at startup, which a status request must never do.
    let keys: Vec<_> = jobs
        .iter()
        .enumerate()
        .map(|(i, job)| serde_json::json!([job.prefix, i]))
        .collect();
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
            db::batch(
                include_str!("readiness.sql"),
                &[],
                &["text", "integer"],
                &keys,
            )?
            .load::<ValueRow>(conn)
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
        let mut rows = rows.into_iter().map(|row| row.data).peekable();
        while let Some(mut v) = rows.next() {
            let mut translations = serde_json::Map::new();
            if let Some(key) = v["other_field"].as_str() {
                translations.insert(key.to_owned(), v["other_text"].clone());
            }
            while let Some(mut child) = rows
                .next_if(|child| child["index"] == v["index"] && child["item_id"] == v["item_id"])
            {
                if let Some(key) = child["other_field"].as_str().map(str::to_owned) {
                    translations.insert(key, child["other_text"].take());
                }
            }
            v["other_translations"] = Value::Object(translations);
            if v["kind"] == "anime"
                && v["index"].as_u64().and_then(|i| anime.get(i as usize)) == Some(&true)
            {
                v["kind"] = Value::String("series".to_owned());
            }
            readiness::prepare(&mut v);
            let evidence: Evidence = serde_json::from_value(v).map_err(db::offline)?;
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

// Simultaneous clients can arrive within a few milliseconds of each other.
// Wait briefly for the same slot, charging that time to the original deadline.
async fn read_permit(reads: &Semaphore) -> Option<SemaphorePermit<'_>> {
    timeout(QUEUE_BUDGET, reads.acquire()).await.ok()?.ok()
}

// Local completions are listed as movies, but their catalogue evidence
// must still come from the private provider.
fn private_completion(shows: &Value, key: &str) -> bool {
    let show = &shows[key];
    show["kind"] == "movie"
        && show["ref"].as_str().and_then(|r| r.strip_prefix("local:")) == Some(key)
}

fn latest(state: &Value, receipts: &Value) -> Vec<Delivery> {
    // Anime is stored in series libraries. The scheduler already resolved the
    // cour offset before writing n. Reuse the same bounded receipt validator.
    let mut jobs = Vec::new();
    for (tag, receipt) in receipts.as_object().into_iter().flatten() {
        let job = &state["jobs"][tag];
        let key = job["key"].as_str().unwrap_or_default();
        let show = &state["shows"][key];
        let delivery = if show["kind"] == "anime" && job.get("kind").is_none_or(|k| k == "anime") {
            let mapped = serde_json::json!({"shows":{"season":{"kind":"series","season":show["season"]}},
                "jobs":{(tag):{"key":"season","tag":job["tag"],"state":job["state"],"n":job["n"]}}});
            policy::delivery(&mapped, tag, receipt)
        } else {
            policy::delivery(state, tag, receipt)
        };
        if let Some(found) = delivery {
            jobs.push(found);
        }
    }
    let priority = |j: &Delivery| {
        let row = &state["jobs"][&j.tag];
        (
            row["key"] == state["detail"]["key"],
            row["at"].as_i64().unwrap_or_default(),
        )
    };
    if jobs.len() > policy::BATCH {
        jobs.select_nth_unstable_by_key(policy::BATCH, |job| std::cmp::Reverse(priority(job)));
        jobs.truncate(policy::BATCH);
    }
    for job in &mut jobs {
        if let Some(key) = state["jobs"][&job.tag]["key"].as_str()
            && private_completion(&state["shows"], key)
        {
            job.kind = "av".to_owned();
        }
    }
    jobs
}

pub(crate) async fn retry_caption(
    pool: &Db,
    owner: &Arc<Acquisition>,
    payload: &Value,
) -> Option<()> {
    let tag = payload["tag"].as_str()?;
    let key = payload["key"].as_str()?;
    let mut state = execute(
        owner,
        "state",
        serde_json::json!({"_readiness":true,"compact":true,"key":key}),
        Duration::from_secs(10),
    )
    .await
    .ok()?;
    if state["preview"] == true || state["jobs"][tag]["key"] != key {
        return None;
    }
    let proof = state["_deliveries"][tag].take();
    let proofs = serde_json::json!({(tag):proof});
    let job = latest(&state, &proofs).pop()?;
    if job.kind == "av" {
        return None;
    }
    annotate(pool, None, &mut state, &proofs).await;
    let id = state["jobs"][tag]["playableId"].as_str()?;
    crate::tasks::background::retry_caption(pool, id, &job.prefix)
        .await
        .ok()
}

pub(crate) async fn annotate(
    pool: &Db,
    changes: Option<&Sender<PathBuf>>,
    state: &mut Value,
    receipts: &Value,
) {
    let jobs = latest(state, receipts);
    if jobs.is_empty() {
        return;
    }
    let matches = timeout(READ_BUDGET, async {
        let permit = read_permit(&READS).await?;
        let anime = jobs
            .iter()
            .map(|job| {
                let key = state["jobs"][&job.tag]["key"].as_str().unwrap_or_default();
                state["shows"][key]["kind"] == "anime"
            })
            .collect();
        lookup(pool, &jobs, changes, permit, anime).await.ok()
    })
    .await
    .ok()
    .flatten();
    apply(state, &jobs, matches.as_deref());
}

fn apply(state: &mut Value, jobs: &[Delivery], matches: Option<&[Vec<Evidence>]>) {
    policy::apply(state, jobs, matches, crate::library::poster::is_poster);
    for job in jobs {
        let row = &mut state["jobs"][&job.tag];
        let stage = row["readiness"]["stage"].as_str();
        if matches!(stage, Some("ready" | "subtitles" | "translation")) {
            row["playableId"] = row["movieId"].clone();
        }
    }
    // Never put private artwork on the mixed subscription dashboard.
    let private: Vec<_> = jobs
        .iter()
        .filter(|job| job.kind == "av")
        .filter_map(|job| state["jobs"][&job.tag]["key"].as_str())
        .filter(|key| private_completion(&state["shows"], key))
        .map(str::to_owned)
        .collect();
    if !private.is_empty()
        && let Some(items) = state["items"].as_array_mut()
    {
        for item in items {
            if private.iter().any(|key| item["id"] == *key) {
                item["image"] = Value::String(String::new());
            }
        }
    }
}
