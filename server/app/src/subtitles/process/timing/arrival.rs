//! Recheck only the exact target-language SRT that accompanied this arrival.
use super::Inspector;
use crate::{
    db,
    media::{captions, sidecars, subtitle_text},
    subtitles::{Task, process::local},
};
use media_format_core::Subtitle;
use std::path::{Path, PathBuf};
use subtitle_core::{Cue, Work, parse, render_text};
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

async fn source(t: &Task, hash: blake3::Hash) -> Work<(PathBuf, Vec<Cue>)> {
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
                return Ok((path, parse(&bytes)?));
            }
        }
        Err(CHANGED)
    })
    .await
    .map_err(|_| CHANGED)?
}

pub(in crate::subtitles::process) async fn inspect(
    t: &Task,
    hash: &str,
) -> Work<(Option<String>, String)> {
    if t.private || t.review || !t.auto_fill || !t.covered || !db::uuid(&t.file_id) || !t.valid() {
        return Err(CHANGED);
    }
    let hash = blake3::Hash::from_hex(hash).map_err(|_| CHANGED)?;
    let (path, cues) = source(t, hash).await?;
    if !subtitle_text::matches(&cues, &t.language, true) {
        return Err("随片字幕与媒体库语言不符，未写入");
    }
    let check = Inspector::default()
        .inspect(t, &cues)
        .await?
        .ok_or("随片字幕时间轴与影片不符，已保留原件等待复核")?;
    let unchanged = spawn_blocking(move || {
        let mut remaining = sidecars::MAX_BYTES;
        original(&path, hash, &mut remaining).is_some()
    })
    .await
    .map_err(|_| CHANGED)?;
    if !unchanged || !t.valid() {
        return Err(CHANGED);
    }
    if check.offset == 0 {
        return Ok((None, check.detail.into()));
    }
    let content = render_text(&cues, t.duration, check.offset)?;
    Ok((
        Some(captions::localized(&content, false, &t.language)),
        format!("随片字幕 · {} · 偏移 {} 毫秒", check.detail, check.offset),
    ))
}
