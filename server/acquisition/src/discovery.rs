//! The controller only calls the authenticated, read-only discovery endpoint.
use crate::{Result, gateways, s, var};
use base64::{Engine, engine::general_purpose::STANDARD};
use mymedia_subscriptions::{anime, discovery::Query, feeds::FeedReport};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::Read,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};

#[cfg(test)]
#[path = "../tests/unit/discovery/tests.rs"]
mod tests;

const INVALID: &str = "订阅查询响应无效";

fn send(query: Query) -> Result<Value> {
    let token = var("MYMEDIA_DISCOVERY_TOKEN");
    let base = var("MYMEDIA_DISCOVERY_URL");
    let unavailable = "订阅查询服务不可用";
    let request = gateways::rpc(
        &base,
        &token,
        "mymedia.subscriptions.v1.SubscriptionsService/Execute",
    )
    .ok_or(unavailable)?;
    // A snapshot must stay responsive when the query service is unavailable.
    let timeout = if matches!(query, Query::Labels) {
        Duration::from_millis(500)
    } else {
        Duration::from_secs(120)
    };
    let request = request
        .timeout(timeout)
        .json(&json!({"action":"query","parametersJson":json!({"query":query}).to_string()}));
    #[cfg(test)]
    let mut response = crate::support::send(request).map_err(|_| unavailable)?;
    #[cfg(not(test))]
    let mut response = request.send().map_err(|_| unavailable)?;
    if response.status() != reqwest::StatusCode::OK {
        let body: Value = serde_json::from_reader(response.take(4096)).unwrap_or_default();
        return Err(mymedia_subscriptions::releases::INDEX_ERRORS
            .iter()
            .copied()
            .find(|&message| body["message"] == message)
            .unwrap_or(unavailable));
    }
    decode_reply(&mut response)
}

fn decode_reply(response: &mut dyn Read) -> Result<Value> {
    let mut data = vec![];
    response
        .take(20 * 1024 * 1024 + 1)
        .read_to_end(&mut data)
        .map_err(|_| INVALID)?;
    if data.len() > 20 * 1024 * 1024 {
        return Err(INVALID);
    }
    #[derive(serde::Deserialize)]
    struct Reply {
        #[serde(rename = "resultJson")]
        result: String,
    }
    let reply: Reply = serde_json::from_slice(&data).map_err(|_| INVALID)?;
    serde_json::from_str(&reply.result).map_err(|_| INVALID)
}

fn execute(query: Query) -> Result<Value> {
    #[cfg(test)]
    if var("MYMEDIA_DISCOVERY_URL").is_empty() {
        return query.run(gateways::sources());
    }
    send(query)
}

fn call<T: DeserializeOwned>(query: Query) -> Result<T> {
    serde_json::from_value(execute(query)?).map_err(|_| INVALID)
}

pub fn labels() -> [String; 2] {
    call(Query::Labels)
        .unwrap_or_else(|_| ["订阅查询服务不可用".into(), "订阅查询服务不可用".into()])
}
pub fn weekly() -> Vec<Value> {
    call(Query::Weekly).unwrap_or_default()
}
pub fn discover(b: &Value, weekly: &dyn Fn() -> Vec<Value>) -> Result<Value> {
    let calendar = if b["kind"] == "anime" && s(&b["q"]).trim().is_empty() {
        weekly()
    } else {
        vec![]
    };
    let mut result: Value = call(Query::Calendar(b.clone(), calendar))?;
    if b["kind"] == "anime" {
        anime::localize(gateways::sources(), result.as_array_mut().ok_or(INVALID)?);
    }
    Ok(result)
}
pub fn episodes(id: i64, renew: bool) -> Result<anime::EpisodeData> {
    call(Query::Episodes(id, renew))
}
pub fn original(input: &Value) -> Result<Value> {
    call(Query::Original(input.clone()))
}
pub fn seasons(reference: &str) -> Result<Vec<i64>> {
    call(Query::Seasons(reference.into()))
}
pub fn season(show: &Value) -> Result<(i64, BTreeSet<i64>)> {
    call(Query::Season(show.clone()))
}
pub fn episode_names(show: &Value) -> Result<BTreeMap<i64, String>> {
    call(Query::EpisodeNames(show.clone()))
}
pub fn people(kind: &str, q: &str) -> Result<Value> {
    call(Query::People(kind.into(), q.into()))
}
pub fn credits(rule: &Value, refresh: bool, aliases: &mut Value) -> Result<Vec<Value>> {
    let (data, profile) = call(Query::Credits(rule.clone(), refresh, aliases.clone()))?;
    *aliases = profile;
    Ok(data)
}
pub fn personal(params: &Value) -> Result<Vec<Value>> {
    call(Query::Personal(params.clone()))
}
pub fn feeds(params: Option<Value>, show: &Value) -> (Vec<Value>, Vec<String>) {
    call(Query::Feeds(params, show.clone())).unwrap_or_else(|e| (vec![], vec![e.into()]))
}
pub fn feed_report(params: Option<Value>, show: &Value) -> FeedReport {
    call(Query::FeedReport(params, show.clone())).unwrap_or_else(|e| FeedReport {
        items: vec![],
        errors: vec![e.into()],
        warnings: vec![],
    })
}
pub fn search(mode: &str, show: &mut Value) -> Result<Vec<Value>> {
    let (data, english): (Vec<Value>, Value) = call(Query::Resources(mode.into(), show.clone()))?;
    if english.is_string() {
        show["_english"] = english
    }
    Ok(data)
}
pub fn quality_episode(r: Value, season: i64, n: i64) -> Result<Option<Value>> {
    #[cfg(test)]
    if var("MYMEDIA_DISCOVERY_URL").is_empty() {
        return call(Query::Quality(r, season, n));
    }
    static CACHE: LazyLock<ManifestCache> = LazyLock::new(ManifestCache::default);
    mymedia_subscriptions::feeds::quality_episode_with(r, season, n, |url| {
        CACHE.read(url, &|| payload(url).map(Arc::from))
    })
}
pub fn pack(show: &Value) -> Result<Option<Value>> {
    call(Query::Pack(show.clone()))
}
pub fn alternative(
    show: &Value,
    id: i64,
    excluded: BTreeSet<String>,
) -> Result<Option<(String, Value)>> {
    call(Query::Alternative(show.clone(), id, excluded))
}
pub fn archive(show: &Value) -> Result<Vec<Value>> {
    call(Query::Archive(show.clone()))
}
pub fn archive_torrent(job: &Value) -> Result<Vec<u8>> {
    decode(Query::ArchiveTorrent(s(&job["url"]).into()))
}
pub fn torrent(input: &str) -> Result<Value> {
    call(Query::Torrent(input.into()))
}
pub fn payload(url: &str) -> Result<Vec<u8>> {
    decode(Query::Payload(url.into()))
}
fn decode(query: Query) -> Result<Vec<u8>> {
    STANDARD.decode(call::<String>(query)?).map_err(|_| INVALID)
}

// Share only allowlisted public torrent metadata. One lock per URL keeps
// unrelated lookups independent. Every caller must still verify the manifest.
type Manifest = Result<Arc<[u8]>>;
type Slot = Arc<Mutex<Option<(Instant, Manifest)>>>;
#[derive(Default)]
struct ManifestCache(Mutex<HashMap<String, Slot>>);
impl ManifestCache {
    fn read(&self, url: &str, load: &dyn Fn() -> Manifest) -> Manifest {
        let slot = {
            let mut entries = self.0.lock().unwrap();
            if entries.len() >= 16 && !entries.contains_key(url) {
                entries.retain(|_, v| {
                    Arc::strong_count(v) > 1
                        || v.lock()
                            .unwrap()
                            .as_ref()
                            .is_some_and(|(until, _)| *until > Instant::now())
                });
                if entries.len() >= 16 {
                    if let Some(key) = entries
                        .iter()
                        .find(|(_, v)| Arc::strong_count(v) == 1)
                        .map(|(k, _)| k.clone())
                    {
                        entries.remove(&key);
                    } else {
                        drop(entries);
                        return load();
                    }
                }
            }
            entries.entry(url.to_owned()).or_default().clone()
        };
        let mut cached = slot.lock().unwrap();
        if let Some((until, data)) = cached.as_ref()
            && *until > Instant::now()
        {
            return data.clone();
        }
        let data = load();
        let ttl = match &data {
            Ok(_) => 600,
            Err(
                "来源 HTTP 302，拒绝重定向"
                | "来源重定向，未跟随"
                | "来源 HTTP 404"
                | "来源 HTTP 429，已限流",
            ) => 60,
            Err(_) => 0,
        };
        *cached = (ttl > 0).then(|| (Instant::now() + Duration::from_secs(ttl), data.clone()));
        data
    }
}
