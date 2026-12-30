use serde_json::{Value, json};
use std::{
    sync::{LazyLock, RwLock},
    time::Duration,
};

static RELEASE: LazyLock<RwLock<Value>> =
    LazyLock::new(|| RwLock::new(json!({"state":"disabled"})));
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn version(s: &str) -> Option<[u32; 3]> {
    let mut fields = s.strip_prefix('v').unwrap_or(s).split('.');
    let mut numbers = [0; 3];
    for value in &mut numbers {
        let part = fields.next()?;
        if part.is_empty()
            || !part.bytes().all(|b| b.is_ascii_digit())
            || (part.len() > 1 && part.starts_with('0'))
        {
            return None;
        }
        *value = part.parse().ok()?;
    }
    fields.next().is_none().then_some(numbers)
}

fn newer_stable(tag: &str, running: &str) -> Option<bool> {
    let (base, candidate) = running
        .split_once("-rc.")
        .map_or((running, false), |(base, _)| (base, true));
    let target = version(tag)?;
    let current = version(base)?;
    Some(target > current || (candidate && target == current))
}

async fn latest() -> Option<Value> {
    let (endpoint, token) = mymedia_peers::integration("release").ok()?;
    let mut reply = mymedia_peers::adapter::send(
        reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .ok()?
            .get(endpoint)
            .bearer_auth(token)
            .header("User-Agent", concat!("MyMedia/", env!("CARGO_PKG_VERSION"))),
    )
    .await
    .ok()?;
    if !reply.status().is_success() {
        return None;
    }
    let mut body = vec![];
    while let Some(chunk) = reply.chunk().await.ok()? {
        if body.len() + chunk.len() > 256 * 1024 {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    let release: Value = serde_json::from_slice(&body).ok()?;
    if release["draft"] == true || release["prerelease"] == true {
        return None;
    }
    let tag = release["tag_name"].as_str()?;
    let newer = newer_stable(tag, VERSION)?;
    let notes: String = release["body"]
        .as_str()
        .unwrap_or("")
        .chars()
        .take(16384)
        .collect();
    Some(json!({"state":if newer{"available"}else{"current"},"tag":tag,"notes":notes}))
}

pub(crate) async fn monitor() {
    if !mymedia_peers::enabled("MYMEDIA_RELEASE_ENABLED") {
        return;
    }
    loop {
        let mut result = latest().await.unwrap_or_else(|| {
            tracing::warn!("release check failed");
            json!({"state":"failed"})
        });
        result["checked"] = json!(chrono::Utc::now().to_rfc3339());
        *RELEASE.write().unwrap() = result;
        tokio::time::sleep(Duration::from_secs(86400)).await;
    }
}

pub(crate) fn report() -> Value {
    let mut details = RELEASE.read().unwrap().clone();
    details["running"] = json!(VERSION);
    details["built"] = json!(env!("MYMEDIA_BUILD_EPOCH"));
    if let Some(revision) = option_env!("MYMEDIA_SOURCE_REVISION") {
        details["revision"] = json!(revision);
    }
    details["api"] = json!(1);
    details
}

#[cfg(test)]
#[path = "../../../../tests/app/monitoring/updates/tests.rs"]
mod tests;
