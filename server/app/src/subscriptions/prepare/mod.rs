//! Prepare metadata on subscription and subtitle candidates during transfers. Only library workers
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
    collections::{BTreeMap, HashMap},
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
    tracks: BTreeMap<u64, Track>,
}
struct Track {
    tag: String,
    status: &'static str,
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
        (l.provider == "auto" || l.provider == provider)
            && l.kind == if kind == "av" { "movie" } else { kind }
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
        .filter(|l| library::subscription_root(Path::new(&l.root)))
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
    if state["preview"] == true {
        return;
    }
    let libs = libraries(pool).await;
    let candidates: Vec<_> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| {
            (row["kind"] == "movie" || row["kind"] == "series")
                && state["kinds"]
                    .as_array()
                    .is_some_and(|k| k.contains(&row["kind"]))
        })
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
    if row["kind"] != "series"
        && let Some(poster) = details["poster"].as_str()
    {
        // Older Apple clients understand TMDB thumbnails but not server paths.
        row["image"] = json!(fields["_preview"].as_str().unwrap_or(poster));
    }
    if row["kind"] == "series"
        && let Some(title) = details["title"].as_str()
        && title.chars().count() <= 300
        && fields["_titleLocale"].is_string()
    {
        if row["originalTitle"].as_str().is_none_or(str::is_empty) {
            row["originalTitle"] = row["title"].clone();
        }
        row["title"] = json!(title);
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
    let raw = metadata::prepare(pool, &w, false).await?;
    let fields = if w.kind == "av" {
        raw
    } else {
        timeout(Duration::from_secs(15), metadata::prepare(pool, &w, true))
            .await
            .ok()
            .flatten()
            .unwrap_or(raw)
    };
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
    if state["live"] != true {
        return;
    }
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
    let downloads = downloads(map.get("jobs").unwrap_or(&Value::Null));
    if let Some(items) = map.get_mut("items").and_then(Value::as_array_mut) {
        for item in items {
            let Some(key) = item["id"].as_str() else {
                continue;
            };
            if let Some(r) = reports.get(key)
                && active.get(key) == Some(&r.identity)
            {
                item["preparation"] = r.visible(downloads.get(key));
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

// Compact snapshots omit anime episode numbers. Match by transfer tag there,
// and use the full worker snapshot as the only source of episode numbers.
type Downloads = BTreeMap<String, Option<u64>>;

fn downloads(jobs: &Value) -> HashMap<String, Downloads> {
    let mut result = HashMap::new();
    for (tag, job) in jobs.as_object().into_iter().flatten() {
        if matches!(
            job["state"].as_str(),
            Some("downloading" | "forcedDL" | "下载中")
        ) && job["progress"].as_f64().is_none_or(|p| p < 1.0)
            && let Some(key) = job["key"].as_str()
        {
            result
                .entry(key.to_owned())
                .or_insert_with(Downloads::new)
                .insert(tag.clone(), job["n"].as_u64());
        }
    }
    result
}

fn targets(kind: &str, active: Option<&Downloads>) -> BTreeMap<u64, String> {
    active
        .into_iter()
        .flatten()
        .filter_map(|(tag, n)| {
            let episode = match kind {
                "movie" | "av" => 0,
                _ => n.filter(|n| *n > 0)?,
            };
            Some((episode, tag.clone()))
        })
        .collect()
}

impl Report {
    fn visible(&self, active: Option<&Downloads>) -> Value {
        let mut result = self.result.clone();
        let tracks: Vec<_> = self
            .tracks
            .iter()
            .filter(|(_, t)| active.is_some_and(|jobs| jobs.contains_key(&t.tag)))
            .collect();
        match tracks.as_slice() {
            [] => {}
            [(episode, track)] => {
                result["episode"] = json!(episode);
                result["subtitles"] = json!(track.status);
            }
            _ => {
                result["subtitles"] = json!(
                    tracks
                        .iter()
                        .map(|(n, t)| format!("第 {n} 集 · {}", t.status))
                        .collect::<Vec<_>>()
                        .join("；")
                );
            }
        }
        result
    }
}

async fn fetch(pool: &Db, key: &str, w: Work, episodes: Vec<u64>) {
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
            let details = view(fields);
            if w.kind == "av" && details["upcoming"] == true {
                exchange(
                    "credit",
                    json!({"key":key, "ref":format!("av:{}", w.id), "date":details["date"]}),
                )
                .await;
            }
            report(key, "details", details);
        }
        fields
    };
    let numbered = w.kind == "av";
    let w = &w;
    let tracks = |fields: Option<Value>| async move {
        for episode in episodes {
            let status = subtitles::prepare(w, fields.as_ref(), episode).await;
            if let Some(track) = REPORTS
                .lock()
                .unwrap()
                .get_mut(key)
                .and_then(|r| r.tracks.get_mut(&episode))
            {
                track.status = status;
                if status.starts_with("已缓存") {
                    track.due = Instant::now() + Duration::from_secs(6 * 3600);
                }
            }
        }
    };
    if numbered {
        tokio::join!(meta, tracks(None));
    } else {
        tracks(meta.await).await;
    }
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
    let active = downloads(&state["jobs"]);
    let mut jobs = vec![];
    let now = Instant::now();
    {
        let mut records = REPORTS.lock().unwrap_or_else(|e| e.into_inner());
        records.retain(|key, r| {
            shows.get(key).is_some_and(|s| {
                s["enabled"] == true && identity(s) == r.identity && work(s, &libs).is_some()
            })
        });
        for (key, show) in shows {
            if show["enabled"] != true {
                continue;
            }
            let Some(w) = work(show, &libs) else { continue };
            let mut pending = targets(&w.kind, active.get(key));
            if let Some(r) = records.get_mut(key) {
                r.tracks.retain(|n, t| pending.get(n) == Some(&t.tag));
                pending.retain(|n, _| r.tracks.get(n).is_none_or(|t| t.due <= now));
                if pending.is_empty() && r.due > now {
                    continue;
                }
            }
            jobs.push((key.clone(), identity(show), w, pending));
        }
    }
    jobs.sort_by_key(|(_, _, w, pending)| (pending.is_empty(), w.kind != "av"));
    let mut batch = tokio::task::JoinSet::new();
    for (key, id, w, pending) in jobs.into_iter().take(2) {
        let pool = pool.clone();
        let due = now + Duration::from_secs(900);
        let episodes = pending.keys().copied().collect();
        {
            let mut records = REPORTS.lock().unwrap();
            let r = records.entry(key.clone()).or_insert_with(|| Report {
                identity: id,
                result: json!({"metadata":"获取中"}),
                due,
                tracks: BTreeMap::new(),
            });
            r.due = due;
            for (n, tag) in pending {
                r.tracks.insert(
                    n,
                    Track {
                        tag,
                        status: "查询中",
                        due,
                    },
                );
            }
        }
        batch.spawn(async move {
            if timeout(Duration::from_secs(180), fetch(&pool, &key, w, episodes))
                .await
                .is_err()
                && let Some(r) = REPORTS.lock().unwrap().get_mut(&key)
            {
                if r.result["metadata"] == "获取中" {
                    r.result["metadata"] = json!("请求超时，稍后重试");
                }
                for track in r.tracks.values_mut().filter(|t| t.status == "查询中") {
                    track.status = "请求超时，稍后重试";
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
