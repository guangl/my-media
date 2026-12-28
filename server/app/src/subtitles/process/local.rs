//! Resolve original sidecars by media-file ID, never by a global title search.
use super::{existing, resolve::Translation, timing};
use crate::{
    db,
    media::{self, captions, language, sidecars, subtitle_text},
    subtitles::{Task, providers},
};
use media_format_core::Subtitle;
use serde_json::Value;
use std::path::{Path, PathBuf};
use subtitle_core::{Cue, Work, parse};

pub(super) struct Track {
    pub(super) cues: Vec<Cue>,
    pub(super) check: timing::Check,
    pub(super) matched: bool,
}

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

fn rank(label: &str, locale: &str) -> u8 {
    if language::matches(label, locale) {
        0
    } else if language::matches(label, "en") {
        1
    } else if language::matches(label, "ja") {
        2
    } else {
        3
    }
}

// After an organizer rename the archive still carries the old stem. Only
// consider trailing language/track qualifiers, never a word in the title.
pub(super) fn label<'a>(name: &'a str, stem: &str, managed: bool) -> &'a str {
    if managed {
        return name;
    }
    if let Some(suffix) = name
        .strip_prefix(stem)
        .and_then(|rest| rest.strip_prefix('.'))
    {
        return suffix;
    }
    let Some((prefix, _)) = name.rsplit_once('.') else {
        return "";
    };
    let mut rest = prefix;
    while let Some((head, qualifier)) = rest.rsplit_once('.') {
        let tag = qualifier.trim_matches(['[', ']', '(', ')']);
        if !(captions::partial(tag)
            || captions::hearing_impaired(tag)
            || !language::tag(tag).is_empty()
            || ["full", "default"]
                .iter()
                .any(|q| tag.eq_ignore_ascii_case(q)))
        {
            break;
        }
        rest = head;
    }
    &prefix[rest.len()..]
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
    let mut candidates = Vec::new();
    for (index, file) in files.into_iter().enumerate() {
        let Some(name) = file.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        // Re-select from original text on a language change. Chaining a new
        // translation through a previous machine translation compounds errors.
        if let Some(tag) = t.generated.as_ref().and_then(|v| v["tag"].as_str())
            && name == format!("mymedia.{tag}.srt")
            && tag != language::tag(&t.language)
        {
            continue;
        }
        let label = label(name, stem, file.parent() == managed.as_deref());
        if !captions::partial(label) {
            candidates.push((
                rank(label, &t.language),
                captions::hearing_impaired(label),
                index < visible,
                file,
            ));
        }
    }
    candidates.sort_by_key(|(priority, hearing, ..)| (*priority, *hearing));
    let mut fallback = None;
    for (priority, _, visible, file) in candidates {
        if fallback.is_some() && priority > 0 {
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
            if visible && priority == 0 {
                source = Some(bytes);
            }
            parsed
        } else {
            existing(&file, 0).await
        };
        if let Ok(cues) = cues {
            let matched = subtitle_text::dialogue(&cues, &t.language, priority == 0);
            if priority == 0 && !matched {
                inspector.reject_candidate();
            } else if translation.accepts(matched)
                && let Some(check) = inspector.inspect(t, &cues).await?
            {
                let track = Track {
                    cues,
                    check,
                    matched,
                };
                if matched {
                    return Ok(Some(track));
                }
                fallback.get_or_insert(track);
            }
        } else {
            inspector.reject_candidate();
        }
        if let Some(bytes) = source {
            inspector.reject_file(&file, &bytes);
        }
    }

    let Some(info) = media::probe::inspect(&t.path)
        .await
        .filter(|probe| probe.status.success())
        .and_then(|probe| serde_json::from_slice::<Value>(&probe.stdout).ok())
    else {
        return Ok(fallback);
    };
    let Some(streams) = info["streams"].as_array() else {
        return Ok(fallback);
    };
    let mut streams: Vec<_> = streams
        .iter()
        .filter(|s| s["codec_type"] == "subtitle")
        .enumerate()
        .take(32)
        .filter(|(_, s)| {
            s["codec_name"]
                .as_str()
                .and_then(Subtitle::codec)
                .is_some_and(Subtitle::text)
                && !s["tags"]["title"].as_str().is_some_and(captions::partial)
                && s["disposition"]["forced"] != 1
                && s["disposition"]["comment"] != 1
        })
        .map(|(idx, s)| {
            let title = s["tags"]["title"].as_str().unwrap_or_default();
            let tag = s["tags"]["language"].as_str().unwrap_or_default();
            (
                rank(&format!("{tag} {title}"), &t.language),
                s["disposition"]["hearing_impaired"] == 1 || captions::hearing_impaired(title),
                idx,
            )
        })
        .collect();
    streams.sort_unstable();
    for (priority, _, index) in streams {
        if fallback.is_some() && priority > 0 {
            break;
        }
        if !t.valid() {
            return Err("文件已变化");
        }
        if let Ok(cues) = existing(path, index).await
            && let Some(check) = timing::native(&cues, t.duration)
        {
            let matched = subtitle_text::dialogue(&cues, &t.language, priority == 0);
            if priority == 0 && !matched {
                inspector.reject_candidate();
                continue;
            }
            if !translation.accepts(matched) {
                continue;
            }
            let track = Track {
                cues,
                check,
                matched,
            };
            if matched {
                return Ok(Some(track));
            }
            fallback.get_or_insert(track);
        }
    }
    Ok(fallback)
}
