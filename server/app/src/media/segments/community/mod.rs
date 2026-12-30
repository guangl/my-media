use super::{Entry, Mark, Marks};
use crate::infrastructure::services::metadata_endpoint;
use crate::library;
use metadata_providers::segments::Query;
pub(super) use metadata_providers::segments::{Identity, Results};
use std::{
    collections::HashMap,
    fs::File,
    io::Read,
    path::Path,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    sync::{Mutex as AsyncMutex, Semaphore},
    time::timeout,
};

fn local(mut data: Identity) -> Identity {
    let path = std::mem::take(&mut data.path);
    let Some(root) = library::check_root(&data.root) else {
        return data;
    };
    for folder in Path::new(&path).ancestors().skip(1).take(2) {
        if !folder.starts_with(&root) {
            break;
        }
        let file = folder.join("tvshow.nfo");
        if file.canonicalize().as_ref().ok() != Some(&file) || !file.is_file() {
            continue;
        }
        let mut xml = String::new();
        if File::open(file)
            .and_then(|f| f.take(1024 * 1024).read_to_string(&mut xml))
            .is_ok()
        {
            data.nfo(&xml);
        }
        break;
    }
    data
}

type Slot = Arc<AsyncMutex<Option<(Instant, Results)>>>;
static CACHE: LazyLock<Mutex<HashMap<String, Slot>>> = LazyLock::new(Mutex::default);
static NETWORK: Semaphore = Semaphore::const_new(4);

fn cache_slot(entry: &Entry, season: u32, episode: u32) -> Slot {
    let key = format!(
        "{}:{}:{}:{season}:{episode}",
        entry.id, entry.version, entry.revision
    );
    let mut cache = CACHE.lock().unwrap();
    if cache.len() >= 1024 {
        cache.retain(|_, v| {
            v.try_lock().map_or(true, |c| {
                c.as_ref().is_some_and(|(until, _)| *until > Instant::now())
            })
        });
    }
    if cache.len() >= 1024
        && !cache.contains_key(&key)
        && let Some(old) = cache.keys().next().cloned()
    {
        cache.remove(&old);
    }
    cache.entry(key).or_default().clone()
}

async fn public_query(entry: &Entry, season: u32, episode: u32) -> Query {
    let mut data = entry.identity.normalized();
    if data.needs_sidecar() {
        let candidate = data.clone();
        if let Ok(Ok(found)) = timeout(
            Duration::from_millis(1050),
            tokio::task::spawn_blocking(move || local(candidate)),
        )
        .await
        {
            data = found;
        }
    }
    Query {
        imdb: data.imdb,
        tmdb: data.tmdb,
        tvdb: data.tvdb,
        season,
        episode,
        duration: entry.duration,
        ..Default::default()
    }
}

pub(super) async fn lookup(entry: &Entry) -> Results {
    if entry.identity.custom_order
        || entry.duration <= 0.
        || std::env::var("MYMEDIA_COMMUNITY_SKIPS").as_deref() == Ok("0")
        || ["op", "ed"]
            .iter()
            .all(|k| entry.edits.contains_key(*k) || entry.detected.contains_key(*k))
    {
        return Results::default();
    }
    let (Ok(season), Ok(episode)) = (entry.season.parse::<u32>(), entry.episode.parse::<u32>())
    else {
        return Results::default();
    };
    if season == 0 || episode == 0 {
        return Results::default();
    }
    let slot = cache_slot(entry, season, episode);
    let mut cached = slot.lock().await;
    if let Some((until, result)) = &*cached
        && Instant::now() < *until
    {
        return result.clone();
    }
    let Ok(_permit) = NETWORK.try_acquire() else {
        return Results::default();
    };
    let query = public_query(entry, season, episode).await;
    let result = match metadata_endpoint() {
        Ok(endpoint) => query.lookup(Some(&endpoint)).await.unwrap_or_default(),
        Err(_) => Results::default(),
    };
    *cached = Some((Instant::now() + result.ttl(), result.clone()));
    result
}

pub(super) fn apply(entry: &Entry, marks: &mut Marks) {
    for kind in ["op", "ed"] {
        if entry.edits.contains_key(kind) || entry.detected.contains_key(kind) {
            continue;
        }
        let local = marks.get(kind).map(|m| (m.start, m.end));
        let interrupted = entry
            .analysis
            .as_ref()
            .and_then(|v| v["candidates"].as_array())
            .is_some_and(|items| {
                items
                    .iter()
                    .any(|v| v["kind"] == kind && v["manualOnly"] == true)
            });
        if let Some((segment, automatic)) =
            entry
                .online
                .candidate(kind, entry.duration, local, interrupted)
        {
            marks.insert(
                kind.into(),
                Mark {
                    start: segment.start,
                    end: segment.end,
                    source: segment.source.clone(),
                    locked: false,
                    manual_only: !automatic,
                },
            );
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/app/media/segments/community/tests.rs"]
mod tests;
