use super::super::Item;
use super::{changed, failed};
use crate::{
    infrastructure::db::{Result, invalid},
    media,
};
use media_format_core::audio;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

// Only attach files carrying the exact suffix emitted by track extraction.
pub(in crate::ingestion::files) fn extracted(suffix: &str) -> bool {
    let mut parts = suffix.split('.');
    let (Some(""), Some(lang), Some(token), Some(ext), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return false;
    };
    let Some((id, stream)) = token.rsplit_once('-') else {
        return false;
    };
    let prefix = match ext {
        "mka" => 'a',
        "srt" | "ass" | "vtt" | "sup" | "mks" => 's',
        _ => return false,
    };
    !lang.is_empty()
        && lang.len() <= 16
        && lang.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && crate::infrastructure::db::uuid(id)
        && stream
            .strip_prefix(prefix)
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

// Index each shared folder only once per preview, including its subtitle folders.
pub(super) type Sidecars = HashMap<PathBuf, Vec<(String, PathBuf)>>;
fn index(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut dirs = vec![dir.to_owned()];
    let mut names = Vec::new();
    while let Some(folder) = dirs.pop() {
        for entry in fs::read_dir(&folder).map_err(failed)? {
            let e = entry.map_err(failed)?;
            let kind = e.file_type().map_err(failed)?;
            if kind.is_dir() && folder == dir && media::captions::folder(&e.path()) {
                dirs.push(e.path());
            } else if kind.is_file()
                && let Ok(name) = e.file_name().into_string()
            {
                names.push((name, e.path()));
            }
        }
    }
    names.sort_unstable();
    Ok(names)
}

pub(super) fn related(item: &Item, organizing: bool, cache: &mut Sidecars) -> Result<Vec<PathBuf>> {
    let path = &item.path;
    let dir = path.parent().ok_or_else(changed)?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(changed)?;
    let mut files = vec![];
    let mut shared = false;
    let mut longer = HashSet::new();
    if !cache.contains_key(dir) {
        cache.insert(dir.to_owned(), index(dir)?);
    }
    let names = &cache[dir];
    let first = names.partition_point(|(name, _)| name.as_str() < stem);
    for (name, p) in &names[first..] {
        if !name.starts_with(stem) {
            break;
        }
        if p == path {
            continue;
        }
        let same_folder = p.parent() == Some(dir);
        if same_folder
            && let Some(other) = p.file_stem().and_then(|v| v.to_str())
            && other.starts_with(stem)
            && p.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
                media::video_extension(&ext.to_ascii_lowercase()) || ext.eq_ignore_ascii_case("iso")
            })
        {
            if other == stem {
                shared = true;
            } else {
                longer.insert(other.to_owned());
            }
        }
        let Some(tail) = p
            .file_name()
            .and_then(|v| v.to_str())
            .and_then(|v| v.strip_prefix(stem))
        else {
            continue;
        };
        let suffix = tail.to_ascii_lowercase();
        let companion = matches!(
            suffix.as_str(),
            ".nfo"
                | ".jpg"
                | ".png"
                | ".webp"
                | "-poster.jpg"
                | "-poster.png"
                | "-fanart.jpg"
                | "-thumb.jpg"
        ) || (organizing
            && matches!(
                suffix.as_str(),
                "-thumb.png"
                    | ".thumb.jpg"
                    | ".thumb.png"
                    | ".poster.jpg"
                    | ".poster.png"
                    | ".fanart.jpg"
                    | ".backdrop.jpg"
                    | "-backdrop.jpg"
                    | ".logo.png"
                    | "-logo.png"
            ));
        let subtitle = suffix.starts_with('.')
            && (media::captions::supported(p) || media::captions::bitmap(p))
            && suffix.rsplit_once('.').is_some_and(|(tags, _)| {
                // Intake may move the video before the scanner archives a
                // .full.eng.srt track. Keep deletion's narrower tag list.
                if organizing
                    && tags
                        .strip_prefix('.')
                        .is_some_and(media::captions::foreign_track)
                {
                    return true;
                }
                tags.split('.').skip(1).all(|t| {
                    matches!(
                        t,
                        "zh" | "cn"
                            | "zh-cn"
                            | "zh-tw"
                            | "zh-hans"
                            | "zh-hant"
                            | "chs"
                            | "cht"
                            | "chi"
                            | "zho"
                            | "sc"
                            | "tc"
                            | "en"
                            | "eng"
                            | "ja"
                            | "jp"
                            | "jpn"
                            | "kor"
                            | "ko"
                            | "forced"
                            | "default"
                            | "sdh"
                            | "简体"
                            | "繁体"
                            | "双语"
                    )
                })
            });
        let audio = organizing
            && same_folder
            && suffix.starts_with('.')
            && suffix.rsplit('.').next().is_some_and(audio::companion);
        if audio || companion || subtitle || (same_folder && extracted(&suffix)) {
            files.push(p.clone())
        }
    }
    if shared {
        if organizing && !files.is_empty() {
            return Err(invalid("同名版本共享附件，请先核对归属"));
        }
        files.clear();
    }
    // Never delete or relocate a sidecar owned by a more specific video.
    files.retain(|file| !media::captions::belongs_to_sibling(file, &longer));
    // Require both actual directory entries. A mixed-case extension on a
    // case-sensitive mount must not cause only one half of a VobSub to move.
    let names: HashSet<_> = files.iter().cloned().collect();
    files.retain(|file| match file.extension().and_then(|s| s.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case("idx") => ["sub", "SUB"]
            .iter()
            .any(|e| names.contains(&file.with_extension(e))),
        Some(ext) if ext.eq_ignore_ascii_case("sub") => ["idx", "IDX"]
            .iter()
            .any(|e| names.contains(&file.with_extension(e))),
        _ => true,
    });
    files.sort();
    files.push(path.clone());
    Ok(files)
}
