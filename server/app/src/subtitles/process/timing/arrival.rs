//! Recheck only the exact target-language SRT that accompanied this arrival.
use super::Inspector;
use crate::{
    infrastructure::db,
    media::{captions, sidecars},
    subtitles::{
        Task,
        process::{local, render},
    },
};
use media_format_core::Subtitle;
use std::path::{Path, PathBuf};
use subtitle_core::subtitle_text;
use subtitle_core::{Work, parse};
use tokio::task::spawn_blocking;

const CHANGED: &str = "随片字幕已变化或无法确认原件，未写入";

fn original(path: &Path, hash: blake3::Hash, remaining: &mut u64) -> Option<Vec<u8>> {
    // Use the same no-follow and stable-file checks as the scanner.
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || !(1..=sidecars::MAX_BYTES).contains(&meta.len()) {
        return None;
    }
    *remaining = remaining.checked_sub(meta.len())?;
    let bytes = captions::read_regular(path, &meta).ok()?;
    (blake3::hash(&bytes) == hash).then_some(bytes)
}

async fn source(t: &Task, hash: blake3::Hash) -> Work<(PathBuf, Vec<u8>)> {
    // Fresh files can remain alongside the video for the first 45 seconds.
    // An organizer rename can leave the old stem in the per-file archive.
    let mut paths = sidecars::discover(&t.path, &t.file_id).await;
    paths.extend(local::archived(&t.file_id).await);
    spawn_blocking(move || {
        // Bound reads across mixed-language collections, including the archive.
        let mut remaining = 32 << 20;
        for path in paths {
            if Subtitle::path(&path) == Some(Subtitle::SubRip)
                && let Some(bytes) = original(&path, hash, &mut remaining)
            {
                return Ok((path, bytes));
            }
        }
        Err(CHANGED)
    })
    .await
    .map_err(|_| CHANGED)?
}

pub(in crate::subtitles::process) enum Outcome {
    Keep(&'static str),
    Correct(String, String),
    Replace(Original),
}

pub(in crate::subtitles::process) struct Original {
    path: PathBuf,
    hash: blake3::Hash,
}

impl Original {
    pub(in crate::subtitles::process) async fn verify(&self, t: &Task) -> Work<()> {
        let path = self.path.clone();
        let hash = self.hash;
        let unchanged = spawn_blocking(move || {
            let mut remaining = sidecars::MAX_BYTES;
            original(&path, hash, &mut remaining).is_some()
        })
        .await
        .map_err(|_| CHANGED)?;
        if !unchanged || !t.valid() {
            return Err(CHANGED);
        }
        Ok(())
    }
}

pub(in crate::subtitles::process) async fn inspect(
    t: &Task,
    hash: &str,
    inspector: &mut Inspector,
) -> Work<Outcome> {
    if t.private || t.review || !t.auto_fill || !t.covered || !db::uuid(&t.file_id) || !t.valid() {
        return Err(CHANGED);
    }
    let hash = blake3::Hash::from_hex(hash).map_err(|_| CHANGED)?;
    let (path, bytes) = source(t, hash).await?;
    let receipt = Original { path, hash };
    let cues = parse(&bytes).unwrap_or_default();
    let check = if subtitle_text::dialogue(&cues, &t.language, true) {
        inspector.inspect(t, &cues).await?
    } else {
        inspector.reject_candidate();
        None
    };
    // Only a failed content check is recoverable. Missing or replaced files
    // and failed audio sampling must never authorize an outbound request.
    receipt.verify(t).await?;
    let Some(check) = check else {
        return Ok(Outcome::Replace(receipt));
    };
    if check.offset == 0 {
        return Ok(Outcome::Keep(check.detail));
    }
    let content = render::subtitle(t, &cues, check.offset).await?;
    Ok(Outcome::Correct(
        captions::localized(&content, false, &t.language),
        format!("随片字幕 · {} · 偏移 {} 毫秒", check.detail, check.offset),
    ))
}
