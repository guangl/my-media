//! Resolve original sidecars by media-file ID, never by a global title search.
use super::{existing, resolve::Translation, timing};
use crate::{
    infrastructure::db,
    media::{self, captions, sidecars},
    subtitles::Task,
};
use media_format_core::Subtitle;
use serde_json::Value;
use std::path::{Path, PathBuf};
pub(super) use subtitle_core::timing::review::Track;
use subtitle_core::{
    Work,
    captions::{sidecar_candidates, stream_candidates},
    intake::{self, Decision},
    parse, providers,
};

pub(super) async fn archived(id: &str) -> Vec<PathBuf> {
    let Some(root) = db::data()
        .canonicalize()
        .ok()
        .map(|p| p.join("shared/subtitles/original"))
    else {
        return Vec::new();
    };
    let Some(dir) = captions::managed_dir(&root, id, false) else {
        return Vec::new();
    };
    if dir.canonicalize().ok() != Some(dir.clone()) {
        return Vec::new();
    }
    let Ok(mut files) = tokio::fs::read_dir(dir).await else {
        return Vec::new();
    };
    let mut candidates = Vec::new();
    while let Ok(Some(file)) = files.next_entry().await {
        let path = file.path();
        if file.file_type().await.is_ok_and(|f| f.is_file())
            && Subtitle::path(&path).is_some_and(Subtitle::text)
            && file
                .metadata()
                .await
                .is_ok_and(|m| (1..=sidecars::MAX_BYTES).contains(&m.len()))
        {
            candidates.push(path);
            if candidates.len() >= 32 {
                break;
            }
        }
    }
    candidates.sort();
    candidates
}

// Prefer a local target-language track, otherwise keep one verified translation
// source. A tag from a video title must never decide the subtitle language.
pub(super) async fn find(
    t: &Task,
    inspector: &mut timing::Inspector,
    translation: &mut Translation,
) -> Work<Option<Track>> {
    let path = Path::new(&t.path);
    let managed = captions::managed_root(false)
        .and_then(|root| captions::managed_dir(&root, &t.file_id, false));
    let stem = path
        .file_stem()
        .and_then(|n| n.to_str())
        .ok_or("文件名无效")?;
    let mut files = sidecars::discover(&t.path, &t.file_id).await;
    let visible = files.len();
    files.extend(archived(&t.file_id).await);
    let candidates = sidecar_candidates(
        files,
        visible,
        stem,
        managed.as_deref(),
        t.generated.as_ref(),
        &t.language,
    );
    let mut fallback = None;
    for candidate in candidates {
        let (file, visible, target) = (candidate.path, candidate.visible, candidate.target);
        if intake::stop(fallback.is_some(), target) {
            break;
        }
        if !t.valid() {
            return Err("文件已变化");
        }
        if !file.canonicalize().is_ok_and(|p| p == file) {
            continue;
        }
        let mut source = None;
        let cues = if Subtitle::path(&file) == Some(Subtitle::SubRip) {
            // Do not let a permissive demuxer silently salvage a broken SRT
            // and prevent a complete copy from another source being tried.
            let Ok(bytes) = providers::local(&file).await else {
                continue;
            };
            let parsed = parse(&bytes);
            if visible && target {
                source = Some(bytes);
            }
            parsed
        } else {
            existing(&file, 0).await
        };
        if let Ok(cues) = cues {
            let decision = intake::decide(&cues, &t.language, target, translation);
            if matches!(decision, Decision::Reject) {
                inspector.reject_candidate();
            }
            if let Decision::Inspect(matched) = decision
                && let Some(check) = inspector.inspect(t, &cues).await?
            {
                let track = Track {
                    cues,
                    check,
                    matched,
                };
                if let Some(track) = intake::prefer(track, &mut fallback) {
                    return Ok(Some(track));
                }
            }
        } else {
            inspector.reject_candidate();
        }
        if let Some(bytes) = source {
            inspector.reject_file(&file, &bytes);
        }
    }

    embedded(t, inspector, translation, fallback).await
}

async fn embedded(
    t: &Task,
    inspector: &mut timing::Inspector,
    translation: &mut Translation,
    mut fallback: Option<Track>,
) -> Work<Option<Track>> {
    let path = Path::new(&t.path);
    let Some(info) = media::probe::inspect(&t.path)
        .await
        .filter(|probe| probe.status.success())
        .and_then(|probe| serde_json::from_slice::<Value>(&probe.stdout).ok())
    else {
        return Ok(fallback);
    };
    for stream in stream_candidates(&info, &t.language, |codec| {
        Subtitle::codec(codec).is_some_and(Subtitle::text)
    }) {
        let (target, index) = (stream.target, stream.index);
        if intake::stop(fallback.is_some(), target) {
            break;
        }
        if !t.valid() {
            return Err("文件已变化");
        }
        if let Ok(cues) = existing(path, index).await
            && let Some(check) = timing::native(&cues, t.duration)
        {
            let matched = match intake::decide(&cues, &t.language, target, translation) {
                Decision::Reject => {
                    inspector.reject_candidate();
                    continue;
                }
                Decision::Skip => continue,
                Decision::Inspect(matched) => matched,
            };
            let track = Track {
                cues,
                check,
                matched,
            };
            if let Some(track) = intake::prefer(track, &mut fallback) {
                return Ok(Some(track));
            }
        }
    }
    Ok(fallback)
}
