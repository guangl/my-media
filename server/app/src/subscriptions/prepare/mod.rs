//! Prepare candidates independently of transfer progress. Only library workers
//! can promote a candidate after identifying the actual delivered file.
use crate::{
    db::{self, Database, Db, TextRow},
    library, metadata,
    prefetch::{Work, cache, enabled},
    providers::valid_id,
    subtitles,
};
use chrono::{NaiveDate, TimeDelta, Utc};
use diesel::sql_query;
use diesel_async::RunQueryDsl;
use futures_util::{StreamExt, stream};
use reqwest::{Client, redirect::Policy};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env,
    path::Path,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    sync::Semaphore,
    time::{sleep, timeout},
};

#[cfg(test)]
mod tests;

static INTERACTIVE: Semaphore = Semaphore::const_new(2);
static SLOTS: Semaphore = Semaphore::const_new(2);
static REPORTS: LazyLock<Mutex<HashMap<String, Report>>> = LazyLock::new(Mutex::default);
struct Report {
    identity: String,
    result: Value,
    due: Instant,
}
#[derive(Deserialize)]
struct Library {
    id: String,
    kind: String,
    language: String,
    root: String,
    provider: String,
}
fn identity(show: &Value) -> String {
    json!([show["kind"], show["ref"], show["bgm"], show["season"]]).to_string()
}

fn work(show: &Value, libs: &[Library]) -> Option<Work> {
    let kind = show["kind"].as_str()?;
    let (provider, id) = match kind {
        "anime" => ("bangumi", show["bgm"].as_u64()?.to_string()),
        "av" | "movie" | "series" => {
            let (p, id) = show["ref"].as_str()?.split_once(':')?;
            if !matches!(
                (kind, p),
                ("av", "av") | ("movie", "wikidata" | "tmdb") | ("series", "tmdb" | "tvmaze")
            ) {
                return None;
            }
            (p, id.to_owned())
        }
        _ => return None,
    };
    if kind == "av" {
        if metadata::harvest::private_flat_number(&id).as_ref() != Some(&id) {
            return None;
        }
    } else if !valid_id(provider, &id) {
        return None;
    }
    let lib = libs.iter().find(|l| {
        let private = l.root.ends_with("/.private-video");
        (l.provider == "auto" || l.provider == provider)
            && if kind == "av" {
                private && l.kind == "movie"
            } else {
                !private && l.kind == kind
            }
    })?;
    let season = if matches!(kind, "anime" | "series") {
        show["season"].as_u64().unwrap_or(1)
    } else {
        0
    };
    if season > 999 {
        return None;
    }
    Some(Work {
        kind: kind.into(),
        automatic: lib.provider == "auto",
        provider: provider.into(),
        id,
        season,
        language: lib.language.clone(),
        library: lib.id.clone(),
        root: lib.root.clone(),
    })
}

async fn libraries(pool: &Db) -> Vec<Library> {
    let Ok(mut conn) = db::connection(pool).await else {
        return vec![];
    };
    let rows=sql_query("SELECT json_build_object('id',l.id,'kind',l.kind,'language',l.language,'root',r,'provider',l.provider)::text AS data FROM mymedia.library l CROSS JOIN LATERAL unnest(l.roots) r WHERE NOT l.retired AND l.provider <> 'local' AND NOT r=ANY(l.unavailable) ORDER BY l.id,r").load::<TextRow>(&mut conn).await.unwrap_or_default();
    drop(conn);
    rows.into_iter()
        .filter_map(|row| serde_json::from_str::<Library>(&row.data).ok())
        .filter(|l| {
            library::subscription_root(Path::new(&l.root))
                || (l.root.ends_with("/.private-video")
                    && Path::new(&l.root)
                        .join(".media-subscriptions-root")
                        .symlink_metadata()
                        .is_ok_and(|m| m.is_file()))
        })
        .collect()
}

fn release_date(text: &str) -> Option<NaiveDate> {
    if let Ok(timestamp) = chrono::DateTime::parse_from_rfc3339(text.trim()) {
        return Some(timestamp.date_naive());
    }
    ["%Y-%m-%d", "%Y/%m/%d", "%B %e, %Y", "%b %e, %Y"]
        .iter()
        .find_map(|fmt| NaiveDate::parse_from_str(text.trim(), fmt).ok())
}

fn view(fields: &Value) -> Value {
    let mut result = json!({});
    for k in [
        "title",
        "original",
        "date",
        "summary",
        "actors",
        "directors",
        "genres",
        "studio",
    ] {
        if let Some(s) = fields[k].as_str().filter(|s| !s.is_empty()) {
            result[k] = json!(
                s.chars()
                    .take(if k == "summary" { 1800 } else { 320 })
                    .collect::<String>()
            );
        }
    }
    if let Some(n) = fields["performerCount"].as_u64().filter(|n| *n > 0) {
        result["performerCount"] = json!(n);
    }
    let compilation = ["genres", "tags", "title", "original"].iter().any(|key| {
        let text = fields[key].as_str().unwrap_or_default().to_lowercase();
        [
            "総集編",
            "総集篇",
            "合集",
            "精選集",
            "精选集",
            "compilation",
            "best of",
        ]
        .iter()
        .any(|tag| text.contains(tag))
    });
    if compilation || result["performerCount"].is_number() {
        result["solo"] = json!(!compilation && result["performerCount"] == 1);
    }
    if let Some(day) = fields["date"].as_str().and_then(release_date) {
        result["date"] = json!(day.to_string());
        result["upcoming"] = json!(day > (Utc::now() + TimeDelta::hours(9)).date_naive());
    }
    if fields["poster"]
        .as_str()
        .is_some_and(crate::poster::is_poster)
    {
        result["poster"] = fields["poster"].clone();
    }
    result
}

// Bound interactive discovery independently of the background scheduler.
// Return the original list in its original order even if a provider stalls.
pub(crate) async fn discover(pool: &Db, body: &mut Value) {
    let Some(rows) = body.as_array_mut().filter(|r| !r.is_empty()) else {
        return;
    };
    let Some(state) = snapshot(true).await else {
        return;
    };
    if state["preview"] == true
        || !state["kinds"]
            .as_array()
            .is_some_and(|k| k.iter().any(|v| v == "movie"))
    {
        return;
    }
    let libs = libraries(pool).await;
    let candidates: Vec<_> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row["kind"] == "movie")
        .filter_map(|(i, row)| Some((i, work(row, &libs)?)))
        .take(8)
        .collect();
    let mut results = stream::iter(candidates)
        .map(|(index, w)| async move {
            let _permit = INTERACTIVE.acquire().await.ok()?;
            let fields = metadata::prepare(pool, &w, false).await?;
            Some((index, fields))
        })
        .buffer_unordered(2);
    while let Some(result) = results.next().await {
        if let Some((i, fields)) = result {
            apply_details(&mut rows[i], &fields);
        }
    }
}

fn apply_details(row: &mut Value, fields: &Value) {
    if let Some(year) = row["year"].as_u64().filter(|n| *n > 0)
        && let Some(date) = fields["date"].as_str().and_then(|v| v.get(..4))
        && date != year.to_string()
    {
        return;
    }
    let details = view(fields);
    if let Some(poster) = details["poster"].as_str() {
        // Older Apple clients understand TMDB thumbnails but not server paths.
        row["image"] = json!(fields["_preview"].as_str().unwrap_or(poster));
    }
    row["details"] = details;
}

pub(crate) async fn details(pool: &Db, show: &Value) -> Option<Value> {
    let _permit = timeout(Duration::from_secs(30), INTERACTIVE.acquire())
        .await
        .ok()?
        .ok()?;
    let state = snapshot(true).await?;
    if state["preview"] == true || !state["kinds"].as_array()?.contains(&show["kind"]) {
        return None;
    }
    let w = work(show, &libraries(pool).await)?;
    let fields = metadata::prepare(pool, &w, false).await?;
    let mut result = view(&fields);
    // A performer catalogue may list the DVD after the digital release.
    if w.kind == "av"
        && let Some(day) = show["releaseDate"].as_str().and_then(release_date)
        && result["date"]
            .as_str()
            .and_then(release_date)
            .is_none_or(|date| day > date || result["upcoming"] != true)
    {
        result["date"] = json!(day.to_string());
        result["upcoming"] = json!(day > (Utc::now() + TimeDelta::hours(9)).date_naive());
    }
    Some(result)
}

pub(crate) fn annotate(state: &mut Value) {
    if !enabled() || state["preview"] == true || !state.is_object() {
        return;
    }
    state["canPrepare"] = json!(true);
    let reports = REPORTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(map) = state.as_object_mut() else {
        return;
    };
    let Some(shows) = map.get("shows") else {
        return;
    };
    let active: HashMap<_, _> = shows
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, show)| show["enabled"] == true)
        .map(|(k, s)| (k.clone(), identity(s)))
        .collect();
    if let Some(items) = map.get_mut("items").and_then(Value::as_array_mut) {
        for item in items {
            let Some(key) = item["id"].as_str() else {
                continue;
            };
            if let Some(r) = reports.get(key)
                && active.get(key) == Some(&r.identity)
            {
                item["preparation"] = r.result.clone();
            }
        }
    }
}
async fn snapshot(compact: bool) -> Option<Value> {
    exchange("state", json!({"compact":compact, "_credits":!compact})).await
}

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

fn report(key: &str, field: &str, value: Value) {
    if let Some(r) = REPORTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_mut(key)
    {
        r.result[field] = value
    }
}

async fn fetch(pool: &Db, key: &str, w: Work, episode: u64) {
    let Ok(_permit) = SLOTS.acquire().await else {
        return;
    };
    let meta = async {
        let fields = metadata::prepare(pool, &w, true).await;
        report(
            key,
            "metadata",
            json!(if fields.is_some() {
                "已获取"
            } else {
                "来源未返回可核实的资料"
            }),
        );
        if let Some(fields) = &fields {
            report(key, "details", view(fields));
        }
        fields
    };
    let tracks = async {
        let result = subtitles::prepare(&w, None, 0).await;
        report(key, "subtitles", json!(result));
    };
    if w.kind == "av" {
        tokio::join!(meta, tracks);
    } else {
        let fields = meta.await;
        report(
            key,
            "subtitles",
            json!(subtitles::prepare(&w, fields.as_ref(), episode).await),
        );
    }
}
fn next_episode(state: &Value, key: &str) -> u64 {
    let show = &state["shows"][key];
    let episode = state["jobs"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .find(|j| j["key"] == key && !matches!(j["state"].as_str(), Some("完成" | "取消")))
        .and_then(|j| j["n"].as_u64());
    let info = &state["status"][key];
    let present = info["have"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
        .max()
        .unwrap_or_default();
    episode
        .or_else(|| info["gaps"].as_array()?.first()?.as_u64())
        .or_else(|| show["episode"].as_u64().filter(|n| *n > present))
        .unwrap_or_else(|| present.saturating_add(1))
}

async fn run(pool: &Db, state: Value) {
    let Some(shows) = state["shows"].as_object() else {
        return;
    };
    if state["live"] != true || state["preview"] == true {
        REPORTS.lock().unwrap().clear();
        return;
    }
    let libs = libraries(pool).await;
    let mut jobs = vec![];
    {
        let mut records = REPORTS.lock().unwrap_or_else(|e| e.into_inner());
        records.retain(|key, _| {
            shows
                .get(key)
                .is_some_and(|s| s["enabled"] == true && work(s, &libs).is_some())
        });
        for (key, show) in shows {
            if show["enabled"] != true {
                continue;
            }
            let Some(w) = work(show, &libs) else { continue };
            let episode = next_episode(&state, key);
            let id = identity(show);
            if records.get(key).is_some_and(|r| {
                r.identity == id && r.due > Instant::now() && r.result["episode"] == episode
            }) {
                continue;
            }
            jobs.push((key.clone(), id, w, episode));
        }
    }
    jobs.sort_by_key(|(_, _, w, _)| w.kind != "av");
    let mut batch = tokio::task::JoinSet::new();
    for (key, id, w, episode) in jobs.into_iter().take(2) {
        let pool = pool.clone();
        REPORTS.lock().unwrap().insert(
            key.clone(),
            Report {
                identity: id,
                result: json!({"metadata":"获取中","subtitles":"查询中","episode":episode}),
                due: Instant::now() + Duration::from_secs(900),
            },
        );
        batch.spawn(async move {
            let done = timeout(Duration::from_secs(180), fetch(&pool, &key, w, episode))
                .await
                .is_ok();
            if let Some(r) = REPORTS.lock().unwrap().get_mut(&key) {
                if !done {
                    for k in ["metadata", "subtitles"] {
                        if matches!(r.result[k].as_str(), Some("获取中" | "查询中")) {
                            r.result[k] = json!("请求超时，稍后重试");
                        }
                    }
                } else if r.result["metadata"] == "已获取"
                    && r.result["subtitles"]
                        .as_str()
                        .is_some_and(|s| s.starts_with("已缓存"))
                {
                    r.due = Instant::now() + Duration::from_secs(6 * 3600);
                }
            }
        });
    }
    // Unseen performer credits are resolved before they become subscriptions.
    // The worker only sends a classification and day back, never a title or URL.
    for candidate in state["_credits"].as_array().into_iter().flatten().take(2) {
        let Some(rule) = candidate["rule"].as_str() else {
            continue;
        };
        let Some(w) = work(candidate, &libs).filter(|w| w.kind == "av") else {
            continue;
        };
        let mut response = json!({"rule":rule,"ref":candidate["ref"]});
        let pool = pool.clone();
        batch.spawn(async move {
            let Ok(permit) = SLOTS.acquire().await else {
                return;
            };
            if let Ok(Some(fields)) =
                timeout(Duration::from_secs(90), metadata::prepare(&pool, &w, false)).await
            {
                let details = view(&fields);
                response["date"] = details["date"].clone();
                response["solo"] = details["solo"].clone();
            }
            drop(permit);
            exchange("credit", response).await;
        });
    }
    while batch.join_next().await.is_some() {}
}

pub(crate) async fn worker(database: Arc<Database>) {
    if !enabled() {
        return;
    }
    let mut clean = Instant::now();
    loop {
        if let Some(pool) = database.configured()
            && let Some(state) = snapshot(false).await
        {
            run(pool, state).await;
        }
        if clean <= Instant::now() {
            cache::clean().await;
            clean = Instant::now() + Duration::from_secs(3600);
        }
        sleep(Duration::from_secs(15)).await;
    }
}
