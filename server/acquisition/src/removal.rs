//! Resolve a confirmed file selection without accepting client-supplied subscription keys.
use crate::{Acquisition, Result, entries, model, s, snapshot};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use subscription_core::anime_reference;

#[derive(Default, Deserialize)]
struct Source {
    kind: String,
    provider: String,
    external_id: String,
    bangumi: String,
    tmdb: String,
    season: String,
    episode: String,
    prefix: String,
}

pub(super) fn identity(show: &Value) -> Value {
    json!({"kind":show["kind"],"title":show["title"],"ref":show["ref"],"bgm":show["bgm"],"year":show["year"],"season":show["season"]})
}

#[derive(Serialize)]
struct Subscription {
    key: String,
    kind: String,
    reference: String,
    season: u64,
    label: String,
    identity: Value,
}

impl Subscription {
    fn read(key: &str, show: &Value) -> Option<Self> {
        let kind = show["kind"].as_str()?;
        let title = show["title"].as_str()?.trim();
        if key.is_empty() || title.is_empty() {
            return None;
        }
        let season = match kind {
            "anime" | "series" => show["season"].as_u64().filter(|s| (1..=999).contains(s))?,
            "movie" | "av" => 0,
            _ => return None,
        };
        let reference = if kind == "anime" {
            anime_reference(show)?
        } else {
            show["ref"].as_str()?.to_owned()
        };
        let category = match kind {
            "anime" => "番剧",
            "series" => "电视剧",
            "movie" => "电影",
            _ => "私密视频",
        };
        let suffix = if season > 0 {
            format!(" · 第 {season} 季")
        } else {
            show["year"]
                .as_u64()
                .filter(|y| *y > 0)
                .map(|year| format!(" ({year})"))
                .unwrap_or_default()
        };
        Some(Self {
            key: key.to_owned(),
            kind: kind.into(),
            reference,
            season,
            label: format!("{category} · {title}{suffix}"),
            identity: identity(show),
        })
    }
}

#[derive(Default)]
struct Targets<'a> {
    works: HashSet<(&'a str, u64, String)>,
    files: HashSet<(&'a str, u64, u64, &'a str)>,
}

impl<'a> Targets<'a> {
    fn add(&mut self, source: &'a Source) {
        let kind = source.kind.as_str();
        let (season, episode) = match kind {
            "anime" | "series" => match (source.season.parse(), source.episode.parse()) {
                (Ok(s @ 1..=999), Ok(e @ 1..)) => (s, e),
                _ => return,
            },
            "movie" | "av" => (0, 0),
            _ => return,
        };
        if !source.prefix.is_empty() {
            self.files.insert((kind, season, episode, &source.prefix));
        }
        let id = &source.external_id;
        if kind == "av" {
            if source.provider == "av" && !id.is_empty() {
                self.works.insert((kind, 0, format!("av:{id}")));
            }
            return;
        }
        if matches!(
            (kind, source.provider.as_str()),
            ("movie", "wikidata") | ("series", "tvmaze")
        ) && !id.is_empty()
        {
            self.works
                .insert((kind, season, format!("{}:{id}", source.provider)));
        }
        let tmdb = if source.provider == "tmdb" && !id.is_empty() {
            id.as_str()
        } else {
            &source.tmdb
        };
        if !tmdb.is_empty() {
            self.works.insert((kind, season, format!("tmdb:{tmdb}")));
            if matches!(kind, "series" | "anime") {
                self.works.insert(("anime", season, format!("tmdb:{tmdb}")));
            }
        }
        if matches!(kind, "series" | "anime") {
            let bgm = if source.provider == "bangumi" && !id.is_empty() {
                id.as_str()
            } else {
                &source.bangumi
            };
            if !bgm.is_empty() {
                self.works
                    .insert(("anime", season, format!("bangumi:{bgm}")));
            }
        }
    }
}

fn receipt_matches(targets: &Targets<'_>, state: &Value, tag: &str, job: &Value) -> bool {
    let Some([device, inode, size, ns]) = snapshot::receipt(state, tag, job) else {
        return false;
    };
    let prefix = format!(
        "{device}:{inode}:{size}:{}:{}:",
        ns / 1_000_000_000,
        ns % 1_000_000_000
    );
    let (season, episode) = if job["kind"] == "series" {
        let show = &state["shows"][s(&job["key"])];
        (
            show["season"].as_u64().unwrap_or_default(),
            job["n"].as_u64().unwrap_or_default(),
        )
    } else {
        (0, 0)
    };
    targets
        .files
        .contains(&(s(&job["kind"]), season, episode, &prefix))
}

fn matches(sources: &[Source], state: &Value) -> Value {
    let mut targets = Targets::default();
    for source in sources {
        targets.add(source);
    }
    let mut keys = HashSet::new();
    let mut busy = HashSet::new();
    for (tag, job) in entries(&state["jobs"]) {
        if model::active(job) {
            busy.insert(s(&job["key"]));
        } else if receipt_matches(&targets, state, tag, job) {
            keys.insert(s(&job["key"]));
        }
    }
    let mut selected = Vec::new();
    for (key, show) in entries(&state["shows"]) {
        let Some(sub) = Subscription::read(key, show) else {
            continue;
        };
        if keys.contains(key.as_str())
            || targets
                .works
                .contains(&(sub.kind.as_str(), sub.season, sub.reference.clone()))
        {
            if busy.contains(key.as_str()) {
                return json!({"busy":sub.label});
            }
            selected.push(sub);
        }
    }
    selected.sort_unstable_by(|a, b| a.key.cmp(&b.key));
    json!({"subscriptions":selected})
}

impl Acquisition {
    pub(super) fn preview_delete(&self, b: &Value) -> Result<Value> {
        let sources: Vec<Source> =
            serde_json::from_value(b["sources"].clone()).map_err(|_| "请选择要删除的源文件")?;
        Ok(matches(&sources, &self.read()))
    }
}

#[cfg(test)]
#[path = "../tests/unit/removal/tests.rs"]
mod tests;
