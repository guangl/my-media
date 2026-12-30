//! Bind local storage and the current file lease to the subtitle service.
use super::{Task, process};
use crate::{
    library::{self, prefetch::cache},
    media,
    metadata::harvest,
};
use serde_json::Value;
use std::{
    fs::Metadata,
    sync::{Arc, LazyLock},
};
use subtitle_core::providers::Pacing;
use subtitle_core::{
    Cue, Work,
    discovery::{self, Job, Prefetch, Storage},
};

pub(super) mod snapshot;

pub(super) struct Local;
impl Storage for Local {
    fn pacing() -> Arc<Pacing> {
        static PACING: LazyLock<Arc<Pacing>> = LazyLock::new(|| {
            Arc::new(Pacing::default().with_peer(|| {
                let url =
                    mymedia_peers::endpoint(&super::setting("MYMEDIA_SUBTITLES_URL")?).ok()?;
                Some((url.into(), super::setting("MYMEDIA_SUBTITLES_TOKEN")?))
            }))
        });
        PACING.clone()
    }
    fn setting(key: &str) -> Option<String> {
        super::setting(key)
    }
    fn version(meta: &Metadata) -> String {
        media::version(meta)
    }
    fn private_number(stem: &str) -> Option<String> {
        harvest::private_flat_number(stem)
    }
    fn number_matches(stem: &str, code: &str) -> bool {
        harvest::private_number_matches(stem, code)
    }
    fn private_enabled(root: &str) -> bool {
        library::private_auto_captions(root)
    }
    async fn read(key: &str, limit: usize) -> Option<Vec<u8>> {
        cache::read(key, limit).await
    }
    async fn store(key: &str, data: &[u8]) -> Work<()> {
        cache::store(key, data)
            .await
            .map_err(|_| "字幕缓存写入失败")
    }
    async fn translate(root: &str, locale: &str, cues: &mut [Cue]) -> Work<()> {
        process::translation::early(root, locale, cues).await
    }
}

impl Job for Task {
    type Storage = Local;
    fn kind(&self) -> &str {
        &self.kind
    }
    fn review(&self) -> bool {
        self.review
    }
    fn private_media(&self) -> bool {
        self.private_media()
    }
    fn path(&self) -> &str {
        &self.path
    }
    fn language(&self) -> &str {
        &self.language
    }
    fn duration(&self) -> f64 {
        self.duration
    }
    fn version(&self) -> &str {
        &self.version
    }
    fn root(&self) -> &str {
        &self.root
    }
    fn auto_fill(&self) -> bool {
        self.auto_fill
    }
    fn valid(&self) -> bool {
        self.valid()
    }
    fn auto_enabled(&self) -> bool {
        self.auto_enabled()
    }
    fn select(&self, guard: String) {
        let _ = self.archive_guard.set(guard);
    }
}

pub(super) async fn prepare(
    w: &crate::library::prefetch::Work,
    fields: Option<&Value>,
    episode: u64,
) -> Work<&'static str> {
    discovery::prepare::<Local>(
        Prefetch {
            kind: &w.kind,
            provider: &w.provider,
            id: &w.id,
            season: w.season,
            language: &w.language,
            root: &w.root,
        },
        fields,
        episode,
    )
    .await
}

#[cfg(test)]
#[path = "../../../../tests/app/subtitles/host/tests.rs"]
mod tests;
