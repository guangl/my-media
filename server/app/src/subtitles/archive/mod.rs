//! Query only the public title, year and (for a series) one exact episode.
//! An archive entry is not a fingerprint match. Language and audio timing are
//! still checked by the common subtitle resolver before publication.
use self::{files::Track, http::Access, identity::Release};
use super::{Task, providers::UNAVAILABLE};
use crate::{db, media::language};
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
