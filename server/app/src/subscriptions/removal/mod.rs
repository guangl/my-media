//! Bind source deletion to specific subscriptions, never to a title search.
use super::{delivery, exchange};
use crate::{
    db::{Result, invalid},
    metadata,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashSet, env, path::Path};

#[cfg(test)]
mod tests;

#[derive(Default, Deserialize)]
pub(crate) struct Metadata {
    kind: String,
    provider: String,
    external_id: String,
    bangumi: String,
    tmdb: String,
}

pub(crate) struct Source<'a> {
    pub metadata: &'a Metadata,
    pub path: &'a Path,
    pub root: &'a Path,
    pub season: &'a str,
    pub episode: &'a str,
    pub fingerprint: &'a str,
}

#[derive(Deserialize, Serialize, PartialEq)]
pub(crate) struct Subscription {
    key: String,
    kind: String,
    reference: String,
    season: u64,
    label: String,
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
            let bgm = show["bgm"].as_u64().unwrap_or_default();
            if bgm > 0 {
                format!("bangumi:{bgm}")
            } else {
                // Imported ANI-RSS subscriptions can carry only a TMDB tag.
                format!("tmdb:{}", metadata::tmdb_hint(title, "")?)
            }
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
        })
    }
}

pub(crate) fn labels(rows: &[Subscription]) -> Vec<&str> {
    rows.iter().map(|row| row.label.as_str()).collect()
}

#[derive(Default)]
struct Targets<'a> {
    works: HashSet<(&'a str, u64, String)>,
    files: HashSet<(&'a str, u64, u64, &'a str)>,
}

impl<'a> Targets<'a> {
    fn add(&mut self, source: &Source<'a>) {
        let meta = source.metadata;
        let kind = meta.kind.as_str();
        let (season, episode) = match kind {
            "anime" | "series" => match (source.season.parse(), source.episode.parse()) {
                (Ok(s @ 1..=999), Ok(e @ 1..)) => (s, e),
                _ => return,
            },
            "movie" | "av" => (0, 0),
            _ => return,
        };
        if let Some(prefix) = source.fingerprint.match_indices(':').nth(4) {
            self.files
                .insert((kind, season, episode, &source.fingerprint[..=prefix.0]));
        }
        let path = source.path.to_str().unwrap_or_default();
        let root = source.root.to_str().unwrap_or_default();
        let id = &meta.external_id;
        if kind == "av" {
            if meta.provider == "av" && !id.is_empty() {
                self.works.insert((kind, 0, format!("av:{id}")));
            }
            return;
        }
        if matches!(
            (kind, meta.provider.as_str()),
            ("movie", "wikidata") | ("series", "tvmaze")
        ) && !id.is_empty()
        {
            self.works
                .insert((kind, season, format!("{}:{id}", meta.provider)));
        }
        let tmdb = if meta.provider == "tmdb" && !id.is_empty() {
            id.as_str()
        } else {
            metadata::tmdb_hint(path, root).unwrap_or(&meta.tmdb)
        };
        if !tmdb.is_empty() {
            self.works.insert((kind, season, format!("tmdb:{tmdb}")));
            if matches!(kind, "series" | "anime") {
                self.works.insert(("anime", season, format!("tmdb:{tmdb}")));
            }
        }
        if matches!(kind, "series" | "anime") {
            let bgm = if meta.provider == "bangumi" && !id.is_empty() {
                id.as_str()
            } else {
                metadata::bangumi_hint(path, root).unwrap_or(&meta.bangumi)
            };
            if !bgm.is_empty() {
                self.works
                    .insert(("anime", season, format!("bangumi:{bgm}")));
            }
        }
    }
}

fn unavailable() -> connectrpc::ConnectError {
    invalid("无法核对关联订阅，请检查订阅服务或取消勾选“同时删除关联订阅”")
}

async fn snapshot() -> Result<Value> {
    exchange("state", json!({"compact":true,"_readiness":true}))
        .await
        .filter(|v| v["shows"].is_object() && v["jobs"].is_object())
        .ok_or_else(unavailable)
}

fn matches(sources: &[Source<'_>], state: &Value) -> Result<Vec<Subscription>> {
    let mut targets = Targets::default();
    for source in sources {
        targets.add(source);
    }
    let mut keys = HashSet::new();
    for (tag, proof) in state["_deliveries"].as_object().into_iter().flatten() {
        if let Some(job) = delivery(state, tag, proof) {
            let (season, episode) = job.episode.unwrap_or_default();
            if targets
                .files
                .contains(&(job.kind.as_str(), season, episode, job.prefix.as_str()))
            {
                keys.insert(state["jobs"][tag]["key"].as_str().ok_or_else(unavailable)?);
            }
        }
    }
    let busy: HashSet<_> = state["jobs"]
        .as_object()
        .ok_or_else(unavailable)?
        .values()
        .filter(|job| !matches!(job["state"].as_str(), Some("完成" | "取消")))
        .filter_map(|job| job["key"].as_str())
        .collect();
    let mut selected = Vec::new();
    for (key, show) in state["shows"].as_object().ok_or_else(unavailable)? {
        let Some(sub) = Subscription::read(key, show) else {
            continue;
        };
        if keys.contains(key.as_str())
            || targets
                .works
                .contains(&(sub.kind.as_str(), sub.season, sub.reference.clone()))
        {
            if busy.contains(key.as_str()) {
                return Err(invalid(&format!(
                    "{} 仍有未结束的任务，请先处理任务或取消勾选“同时删除关联订阅”",
                    sub.label
                )));
            }
            selected.push(sub);
        }
    }
    selected.sort_unstable_by(|a, b| a.key.cmp(&b.key));
    Ok(selected)
}

pub(crate) async fn preview(sources: &[Source<'_>]) -> Result<Vec<Subscription>> {
    if env::var("MYMEDIA_SUBSCRIPTIONS_URL")
        .unwrap_or_default()
        .trim()
        .is_empty()
    {
        return Ok(Vec::new());
    }
    matches(sources, &snapshot().await?)
}

pub(crate) async fn execute(rows: &[Subscription]) -> Result<()> {
    // A large unlink batch may take time. Check identities again and never
    // expand the confirmed set to include newly created subscriptions.
    let state = snapshot()
        .await
        .map_err(|_| invalid("源文件已删除，无法复查订阅，未执行退订。请在订阅页核对"))?;
    for row in rows {
        if Subscription::read(&row.key, &state["shows"][&row.key]).as_ref() != Some(row) {
            return Err(invalid(
                "源文件已删除，关联订阅已变化，未执行退订。请在订阅页核对",
            ));
        }
    }
    for (index, row) in rows.iter().enumerate() {
        if !exchange("delete", json!({"key":row.key}))
            .await
            .is_some_and(|v| v["ok"] == true)
        {
            return Err(invalid(&format!(
                "源文件已删除，已确认删除 {index}/{} 个订阅。无法确认“{}”的删除结果，请在订阅页核对",
                rows.len(),
                row.label
            )));
        }
    }
    Ok(())
}
