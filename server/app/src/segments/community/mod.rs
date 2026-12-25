use super::{Entry, Mark, Marks, valid_range};
use crate::{library, providers};
use regex::Regex;
use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;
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

#[derive(Default, Deserialize, Clone)]
#[serde(default)]
pub(super) struct Identity {
    root: String,
    path: String,
    pub(super) imdb: String,
    pub(super) tmdb: String,
    tvdb: String,
    custom_order: bool,
}

impl Identity {
    fn add(&mut self, name: &str, value: &str) {
        let value = value.trim();
        match name {
            "imdb" if self.imdb.is_empty() && valid_imdb(value) => self.imdb = value.into(),
            "tmdb" if self.tmdb.is_empty() && providers::valid_id("tmdb", value) => {
                self.tmdb = value.into()
            }
            "tvdb" if self.tvdb.is_empty() && providers::valid_id("tvdb", value) => {
                self.tvdb = value.into()
            }
            _ => {}
        }
    }

    pub(super) fn nfo(&mut self, xml: &str) {
        let Ok(document) = roxmltree::Document::parse(xml) else {
            return;
        };
        let root = document.root_element();
        if !root.has_tag_name("tvshow") {
            return;
        }
        let mut ids = Self::default();
        for node in root.children().filter(|n| n.is_element()) {
            let name = match node.tag_name().name() {
                "uniqueid" => node.attribute("type").unwrap_or_default(),
                "imdbid" => "imdb",
                "tmdbid" => "tmdb",
                "tvdbid" => "tvdb",
                _ => continue,
            };
            ids.add(name, node.text().unwrap_or_default());
        }
        for (a, b) in [
            (&self.tmdb, &ids.tmdb),
            (&self.imdb, &ids.imdb),
            (&self.tvdb, &ids.tvdb),
        ] {
            if !a.is_empty() && !b.is_empty() && a != b {
                return;
            }
        }
        self.add("tmdb", &ids.tmdb);
        self.add("imdb", &ids.imdb);
        self.add("tvdb", &ids.tvdb);
    }

    fn folder_tags(&mut self) {
        static TAG: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)[\[{](tmdb|imdb|tvdb)(?:id)?[-=](tt[0-9]+|[0-9]+)[\]}]").unwrap()
        });
        let path = self.path.clone();
        for folder in Path::new(&path).ancestors().skip(1).take(2) {
            if !folder.starts_with(&self.root) {
                break;
            }
            if let Some(name) = folder.file_name().and_then(|n| n.to_str()) {
                for tag in TAG.captures_iter(name) {
                    self.add(&tag[1].to_ascii_lowercase(), &tag[2]);
                }
            }
        }
    }

    fn local(mut self) -> Self {
        let path = std::mem::take(&mut self.path);
        let Some(root) = library::check_root(&self.root) else {
            return self;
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
                self.nfo(&xml);
            }
            break;
        }
        self
    }
}

fn valid_imdb(id: &str) -> bool {
    id.strip_prefix("tt")
        .is_some_and(|n| (7..=8).contains(&n.len()) && n.bytes().all(|c| c.is_ascii_digit()))
}

#[derive(Clone, Default)]
pub(super) struct Results {
    pub(super) intro: Value,
    pub(super) tidb: Value,
}

type Slot = Arc<AsyncMutex<Option<(Instant, Results)>>>;
static CACHE: LazyLock<Mutex<HashMap<String, Slot>>> = LazyLock::new(Mutex::default);
static NETWORK: Semaphore = Semaphore::const_new(4);
static HTTP: LazyLock<Client> = LazyLock::new(|| {
    Client::builder()
        .user_agent("MyMedia/0.1 (home media library)")
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_millis(2200))
        .build()
        .unwrap()
});

async fn get(url: &str, query: &[(&str, &str)]) -> Option<Value> {
    let mut response = HTTP
        .get(url)
        .query(query)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let mut body = Vec::new();
    while let Some(bytes) = response.chunk().await.ok()? {
        if body.len() + bytes.len() > 65536 {
            return None;
        }
        body.extend(bytes);
    }
    serde_json::from_slice(&body).ok()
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
    let key = format!(
        "{}:{}:{}:{season}:{episode}",
        entry.id, entry.version, entry.revision
    );
    let slot = {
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
    };
    let mut cached = slot.lock().await;
    if let Some((until, result)) = &*cached
        && Instant::now() < *until
    {
        return result.clone();
    }
    let Ok(_permit) = NETWORK.try_acquire() else {
        return Results::default();
    };
    let ids = &entry.identity;
    let mut data = Identity {
        root: ids.root.clone(),
        path: ids.path.clone(),
        ..Default::default()
    };
    data.add("imdb", &ids.imdb);
    data.add("tmdb", &ids.tmdb);
    data.add("tvdb", &ids.tvdb);
    data.folder_tags();
    if data.imdb.is_empty() || data.tmdb.is_empty() {
        let local = data.clone();
        if let Ok(Ok(found)) = timeout(
            Duration::from_millis(1050),
            tokio::task::spawn_blocking(move || local.local()),
        )
        .await
        {
            data = found;
        }
    }
    let s = season.to_string();
    let e = episode.to_string();
    let ms = (entry.duration * 1000.).round().to_string();
    let (intro, tidb) = tokio::join!(
        async {
            if data.imdb.is_empty() {
                return None;
            }
            let response = get(
                "https://api.introdb.app/segments",
                &[("imdb_id", &data.imdb), ("season", &s), ("episode", &e)],
            )
            .await?;
            (response["imdb_id"] == data.imdb
                && response["season"] == season
                && response["episode"] == episode
                && response["is_movie"] != true)
                .then_some(response)
        },
        async {
            let (name, id) = if !data.tmdb.is_empty() {
                ("tmdb_id", &data.tmdb)
            } else if !data.imdb.is_empty() {
                ("imdb_id", &data.imdb)
            } else if !data.tvdb.is_empty() {
                ("tvdb_id", &data.tvdb)
            } else {
                return None;
            };
            let response = get(
                "https://api.theintrodb.org/v4/media",
                &[
                    (name, id),
                    ("season", &s),
                    ("episode", &e),
                    ("duration_ms", &ms),
                ],
            )
            .await?;
            (response["type"] == "tv"
                && response["season"] == season
                && response["episode"] == episode
                && (data.tvdb.is_empty() || response["tvdb_id"].as_u64() == data.tvdb.parse().ok()))
            .then_some(response)
        }
    );
    let ttl = if intro.is_some() && tidb.is_some() {
        21600
    } else if intro.is_some() || tidb.is_some() {
        900
    } else {
        120
    };
    let result = Results {
        intro: intro.unwrap_or_default(),
        tidb: tidb.unwrap_or_default(),
    };
    *cached = Some((Instant::now() + Duration::from_secs(ttl), result.clone()));
    result
}

fn range(v: &Value, duration: f64) -> Option<(f64, f64)> {
    let start = v["start_ms"].as_u64()? as f64 / 1000.;
    let end = v["end_ms"].as_u64()? as f64 / 1000.;
    if end > duration + 0.1 {
        return None;
    }
    let end = end.min(duration);
    (valid_range(start, end, duration) && (1.0..=300.).contains(&(end - start)))
        .then_some((start, end))
}

impl Results {
    pub(super) fn merge(&self, entry: &Entry, marks: &mut Marks) {
        for (kind, left, right) in [("op", "intro", "intro"), ("ed", "outro", "credits")] {
            if entry.edits.contains_key(kind) || entry.detected.contains_key(kind) {
                continue;
            }
            let a = range(&self.intro[left], entry.duration);
            let rows = self.tidb[right].as_array();
            let b = rows
                .filter(|rows| rows.len() == 1)
                .and_then(|rows| range(&rows[0], entry.duration));
            let close =
                |(s, e): (f64, f64), (x, y): (f64, f64)| (s - x).abs() <= 3. && (e - y).abs() <= 3.;
            let (start, end, source, agreed) = match (a, b) {
                (Some(x), Some(y)) if close(x, y) => {
                    (x.0.max(y.0), x.1.min(y.1), "community", true)
                }
                (Some((s, e)), None) => (s, e, "introdb", false),
                (None, Some((s, e))) => (s, e, "theintrodb", false),
                _ => continue,
            };
            if !valid_range(start, end, entry.duration) {
                continue;
            }
            let local = marks.get(kind);
            if let Some(m) = local
                && !close((start, end), (m.start, m.end))
            {
                continue;
            }
            // Never turn an interrupted match into an automatic skip.
            let interrupted = entry
                .analysis
                .as_ref()
                .and_then(|v| v["candidates"].as_array())
                .is_some_and(|items| {
                    items
                        .iter()
                        .any(|v| v["kind"] == kind && v["manualOnly"] == true)
                });
            let confirmed = (agreed || local.is_some()) && !interrupted;
            marks.insert(
                kind.into(),
                Mark {
                    start,
                    end,
                    source: source.into(),
                    locked: false,
                    manual_only: !confirmed,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests;
