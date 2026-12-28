//! Query only the public title, year and (for a series) one exact episode.
//! An archive entry is not a fingerprint match. Language and audio timing are
//! still checked by the common subtitle resolver before publication.
use self::{files::Track, http::Access, identity::Release};
use super::{Task, providers::UNAVAILABLE};
use crate::{db, media::language, subscriptions::prepare::cache};
use std::collections::VecDeque;
use subtitle_core::{Cue, Work};

mod files;
mod http;
mod identity;
mod snapshot;
#[cfg(test)]
mod tests;

const BAD: &str = "档案字幕与索引不一致或内容无效";
const MAX_ITEMS: usize = 2;
const MAX_DOWNLOADS: usize = 3;

pub(super) struct Candidate {
    pub(super) label: &'static str,
    pub(super) matched: bool,
    pub(super) source: String,
}

pub(super) struct Search {
    access: Access,
    release: Release,
    guard: String,
    items: VecDeque<String>,
    tracks: VecDeque<Track>,
    remaining: usize,
    allow_foreign: bool,
}

fn public(t: &Task) -> bool {
    !t.review && !t.private_media()
}

impl Search {
    pub(super) async fn new(
        pool: &db::Db,
        t: &Task,
        allow_foreign: bool,
        wait_for_identity: bool,
    ) -> Work<Option<Self>> {
        if !public(t) || language::tag(&t.language).is_empty() {
            return Ok(None);
        }
        let Some(metadata) = snapshot::load(pool, t, wait_for_identity).await? else {
            return Ok(None);
        };
        Self::lookup(t, metadata, allow_foreign).await
    }

    // Only the winning track carries a guard into translation and publication.
    // A rejected download must not constrain a later local transcription.
    pub(super) fn select(&self, task: &Task) {
        let _ = task.archive_guard.set(self.guard.clone());
    }

    async fn lookup(
        t: &Task,
        metadata: snapshot::Metadata,
        allow_foreign: bool,
    ) -> Work<Option<Self>> {
        if !public(t) || language::tag(&t.language).is_empty() {
            return Ok(None);
        }
        let Some(release) = Release::new(&metadata) else {
            return Ok(None);
        };
        let mut access = Access::new()?;
        let reply = access.json(t, release.query(), 128 * 1024).await?;
        let items = release.items(&reply);
        Ok((!items.is_empty()).then_some(Self {
            access,
            release,
            guard: metadata.guard,
            items,
            tracks: VecDeque::new(),
            remaining: MAX_DOWNLOADS,
            allow_foreign,
        }))
    }

    pub(super) async fn next(&mut self, t: &Task) -> Option<Work<(Candidate, Vec<Cue>)>> {
        if self.remaining == 0 {
            return None;
        }
        // Try a native track before looking for more items. If only foreign
        // tracks are available, prefer a native one from the next edition.
        while self
            .tracks
            .front()
            .is_none_or(|track| !track.candidate.matched)
        {
            let Some(id) = self.items.pop_front() else {
                break;
            };
            let url = http::url(&format!("/metadata/{id}"));
            match self.access.json(t, url, 2 * 1024 * 1024).await {
                Ok(item) if self.release.accepts(&item["metadata"], &id) => {
                    let tracks = files::tracks(&item, &id, &t.language, self.allow_foreign);
                    self.tracks.extend(tracks);
                    self.tracks
                        .make_contiguous()
                        .sort_by_key(|track| track.rank);
                    self.tracks.truncate(MAX_DOWNLOADS);
                }
                Err(UNAVAILABLE) => {
                    self.remaining = 0;
                    return Some(Err(UNAVAILABLE));
                }
                _ => continue,
            }
        }
        let track = self.tracks.pop_front()?;
        self.remaining -= 1;
        let bytes = self.access.get(t, track.url.clone(), track.size).await;
        if matches!(bytes, Err(UNAVAILABLE)) {
            self.remaining = 0;
        }
        Some(bytes.and_then(|bytes| track.parse(&bytes)))
    }
}

pub(super) async fn prepare(
    w: &crate::subscriptions::prepare::Work,
    fields: &serde_json::Value,
    episode: u64,
) -> Work<&'static str> {
    let meta = snapshot::Metadata {
        kind: w.kind.clone(),
        provider: w.provider.clone(),
        external_id: w.id.clone(),
        series: fields["title"].as_str().unwrap_or_default().into(),
        original: fields["original"].as_str().unwrap_or_default().into(),
        year: fields["date"]
            .as_str()
            .and_then(|s| s.get(..4))
            .and_then(|s| s.parse().ok())
            .unwrap_or_default(),
        season: w.season as i32,
        episode: if w.kind == "movie" {
            0
        } else {
            episode.try_into().unwrap_or_default()
        },
        guard: "candidate".into(),
    };
    let Some(release) = Release::new(&meta) else {
        return Ok("等待确认年份或集号");
    };
    let access = Access::new()?;
    let query = release.query();
    let raw = access.early(query.clone(), 128 * 1024).await?;
    let reply = serde_json::from_slice(&raw).map_err(|_| BAD)?;
    for id in release.items(&reply) {
        let url = http::url(&format!("/metadata/{id}"));
        let info = access.early(url.clone(), 2 * 1024 * 1024).await?;
        let item: serde_json::Value = serde_json::from_slice(&info).map_err(|_| BAD)?;
        if !release.accepts(&item["metadata"], &id) {
            continue;
        }
        for track in files::tracks(&item, &id, &w.language, true) {
            let file = track.url.clone();
            let bytes = access.early(file.clone(), track.size).await?;
            if track.parse(&bytes).is_err() {
                continue;
            }
            for (u, data) in [(&file, &bytes), (&url, &info), (&query, &raw)] {
                cache::store(u.as_str(), data)
                    .await
                    .map_err(|_| "字幕缓存写入失败")?;
            }
            return Ok("已缓存，待校时");
        }
    }
    Ok("暂无匹配，入库后查指纹")
}
