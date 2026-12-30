//! Prepare metadata on subscription and subtitle candidates during transfers. Only library workers
//! can promote a candidate after identifying the actual delivered file.
use crate::{
    infrastructure::db::{self, Database, Db},
    library,
    library::prefetch::{Work, cache, enabled},
    metadata,
    subscriptions::exchange,
    subtitles,
};
use chrono::Utc;
use diesel::{
    QueryableByName, sql_query,
    sql_types::{Array, Text},
};
use diesel_async::RunQueryDsl;
use futures_util::{StreamExt, stream};
use metadata_providers::refresh::preview;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};
use subscription_core::{Downloads, downloads, identity, targets};
use tokio::{
    sync::Semaphore,
    time::{sleep, timeout},
};

#[cfg(test)]
#[path = "../../../../tests/app/tasks/subscription_prefetch/tests.rs"]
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
#[derive(QueryableByName)]
struct LibraryRoots {
    #[diesel(sql_type=Text)]
    id: String,
    #[diesel(sql_type=Text)]
    kind: String,
    #[diesel(sql_type=Text)]
    language: String,
    #[diesel(sql_type=Text)]
    provider: String,
    #[diesel(sql_type=Array<Text>)]
    roots: Vec<String>,
    #[diesel(sql_type=Array<Text>)]
    unavailable: Vec<String>,
}
struct Library {
    id: String,
    kind: String,
    language: String,
    root: String,
    provider: String,
}
fn work(show: &Value, libs: &[Library]) -> Option<Work> {
    let subscription = subscription_core::prefetch(show)?;
    let kind = subscription.kind;
    let provider = subscription.provider.as_str();
    let id = subscription.id;
    let (lib, automatic) = preview::for_library(
        kind,
        provider,
        &id,
        libs.iter()
            .map(|lib| (lib, lib.kind.as_str(), lib.provider.as_str())),
    )?;
    let season = subscription.season;
    Some(Work {
        kind: kind.into(),
        automatic,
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
    let rows = sql_query(
        "SELECT id::text,kind,language,provider,roots,unavailable
        FROM mymedia.library WHERE NOT retired AND provider <> 'local' ORDER BY id",
    )
    .load::<LibraryRoots>(&mut *conn)
    .await
    .unwrap_or_default();
    drop(conn);
    let mut result = Vec::new();
    for mut row in rows {
        row.roots.sort();
        for root in row.roots {
            if !row.unavailable.contains(&root) && library::subscription_root(Path::new(&root)) {
                result.push(Library {
                    id: row.id.clone(),
                    kind: row.kind.clone(),
                    language: row.language.clone(),
                    provider: row.provider.clone(),
                    root,
                });
            }
        }
    }
    result
}

pub(crate) async fn for_download(pool: &Db, show: &Value) -> Option<Value> {
    timeout(Duration::from_secs(10), async {
        let w = work(show, &libraries(pool).await)?;
        let fields = metadata::prepare(pool, &w, false).await?;
        Some(view(&fields))
    })
    .await
    .ok()
    .flatten()
}

fn view(fields: &Value) -> Value {
    preview::view(fields, Utc::now(), library::poster::is_poster)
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
    enrich(pool, rows, &state).await;
}

async fn enrich(pool: &Db, rows: &mut [Value], state: &Value) {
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
    preview::apply_details(row, fields, Utc::now(), library::poster::is_poster)
}

pub(crate) async fn details(pool: &Db, show: &Value) -> Option<Value> {
    let _permit = timeout(Duration::from_secs(30), INTERACTIVE.acquire())
        .await
        .ok()?
        .ok()?;
    let state = snapshot(true).await?;
    show_details(pool, show, &state).await
}

async fn show_details(pool: &Db, show: &Value, state: &Value) -> Option<Value> {
    if state["preview"] == true || !state["kinds"].as_array()?.contains(&show["kind"]) {
        return None;
    }
    let w = work(show, &libraries(pool).await)?;
    let raw = metadata::prepare(pool, &w, false).await?;
    let fields = if preview::numbered(&w.kind) {
        raw
    } else {
        timeout(Duration::from_secs(15), metadata::prepare(pool, &w, true))
            .await
            .ok()
            .flatten()
            .unwrap_or(raw)
    };
    Some(preview::details(
        show,
        &fields,
        Utc::now(),
        library::poster::is_poster,
    ))
}

pub(crate) fn annotate(state: &mut Value) {
    let reports = REPORTS.lock().unwrap_or_else(|e| e.into_inner());
    subscription_core::annotate(state, enabled(), |key, id, active| {
        reports
            .get(key)
            .filter(|r| r.identity == id)
            .map(|r| r.visible(active))
    });
}
async fn snapshot(compact: bool) -> Option<Value> {
    exchange("state", json!({"compact":compact, "_credits":!compact})).await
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

impl Report {
    fn visible(&self, active: Option<&Downloads>) -> Value {
        let tracks: Vec<_> = self
            .tracks
            .iter()
            .filter(|(_, t)| active.is_some_and(|jobs| jobs.contains_key(&t.tag)))
            .map(|(ep, t)| (*ep, t.status))
            .collect();
        subscription_core::preparation(self.result.clone(), &tracks)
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
            if let Some(credit) = preview::upcoming_credit(&w.kind, &w.id, key, &details) {
                exchange("credit", credit).await;
            }
            report(key, "details", details);
        }
        fields
    };
    let numbered = preview::numbered(&w.kind);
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
    jobs.sort_by_key(|(_, _, w, pending)| {
        subscription_core::preparation_priority(!pending.is_empty(), &w.kind)
    });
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
        let Some(w) = work(candidate, &libs).filter(|w| preview::numbered(&w.kind)) else {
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
