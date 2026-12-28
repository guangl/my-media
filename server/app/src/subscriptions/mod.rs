//! A completed transfer proves delivery, not that the library can play it.
//! Match only service-issued receipts, never names or container-specific paths.
use crate::infrastructure::{
    db::{self, Db, ValueRow},
    rpc::{
        self,
        mymedia::subscriptions::v1::{ExecuteRequest, ExecuteResponse},
    },
};
use diesel::result::Error;
use diesel_async::{RunQueryDsl, SimpleAsyncConnection};
use readiness::{Evidence, Verify};
use reqwest::StatusCode;
use serde_json::Value;
use std::{env, path::PathBuf, time::Duration};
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

pub(crate) fn endpoint() -> Option<(String, String)> {
    if host::local().is_some() {
        return Some((String::new(), String::new()));
    }
    let url = env::var("MYMEDIA_SUBSCRIPTIONS_URL").ok()?;
    let token = env::var("MYMEDIA_SUBSCRIPTIONS_TOKEN").ok()?;
    (!url.trim().is_empty()).then_some((url, token))
}

pub(crate) async fn exchange(action: &str, payload: Value) -> Option<Value> {
    let (url, token) = endpoint()?;
    if host::local().is_none() && token.len() < 16 {
        return None;
    }
    let result = execute(&url, &token, action, &payload, Duration::from_secs(10))
        .await
        .ok()?;
    Some(result.value)
}

// Local commands already return a parsed value. Preserve the original wire
// representation only for remote responses that can pass through unchanged.
pub(crate) struct Reply {
    pub value: Value,
    pub raw: Option<String>,
}

pub(crate) async fn execute(
    base: &str,
    token: &str,
    action: &str,
    payload: &Value,
    timeout: Duration,
) -> Result<Reply, (StatusCode, String)> {
    if let Some(service) = host::local() {
        if !payload.is_object() {
            return Err((StatusCode::BAD_REQUEST, "订阅参数必须为对象".into()));
        }
        let (action, body, service) = (action.to_owned(), payload.clone(), service.clone());
        return tokio::time::timeout(
            timeout,
            spawn_blocking(move || service.command(&action, &body)),
        )
        .await
        .map_err(|_| {
            (
                StatusCode::GATEWAY_TIMEOUT,
                "订阅操作超时，请核对任务状态".into(),
            )
        })?
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "订阅执行失败".into()))?
        .map(|value| Reply { value, raw: None })
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_owned()));
    }
    let request = ExecuteRequest {
        action: action.to_owned(),
        parameters_json: payload.to_string(),
        ..Default::default()
    };
    let reply: ExecuteResponse = rpc::call_with(
        base,
        "/mymedia.subscriptions.v1.SubscriptionsService/Execute",
        &request,
        token,
        timeout,
    )
    .await?;
    let value = serde_json::from_str(&reply.result_json).map_err(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "订阅服务返回了无效响应".to_owned(),
        )
    })?;
    Ok(Reply {
        value,
        raw: Some(reply.result_json),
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
        for row in rows {
            let mut v = row.data;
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
    let mut jobs = policy::latest(state, receipts);
    for job in &mut jobs {
        if let Some(key) = state["jobs"][&job.tag]["key"].as_str()
            && private_completion(&state["shows"], key)
        {
            job.kind = "av".to_owned();
        }
    }
    jobs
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
        lookup(pool, &jobs, changes, permit).await.ok()
    })
    .await
    .ok()
    .flatten();
    apply(state, &jobs, matches.as_deref());
}

fn apply(state: &mut Value, jobs: &[Delivery], matches: Option<&[Vec<Evidence>]>) {
    policy::apply(state, jobs, matches, crate::library::poster::is_poster);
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
