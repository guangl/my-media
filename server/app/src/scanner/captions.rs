use super::files::File;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub(crate) fn folder(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| {
            matches!(
                name.to_ascii_lowercase().as_str(),
                "subs" | "sub" | "subtitles" | "字幕"
            )
        })
}
pub(crate) fn supported(path: &Path) -> bool {
    path.extension()
        .and_then(|n| n.to_str())
        .is_some_and(|name| {
            matches!(
                name.to_ascii_lowercase().as_str(),
                "srt" | "ass" | "ssa" | "vtt"
            )
        })
}
// Bitmap tracks are not text translation inputs. An unpaired .sub can also
// be an unrelated file, so never claim it without the matching index.
pub(crate) fn bitmap(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
        return false;
    };
    let regular = |p: &Path, max: u64| {
        p.symlink_metadata()
            .is_ok_and(|m| m.is_file() && (1..=max).contains(&m.len()))
    };
    let small = 8 << 20;
    let large = 128 << 20;
    match ext.to_ascii_lowercase().as_str() {
        "sup" | "mks" => regular(path, large),
        "idx" => {
            regular(path, small)
                && ["sub", "SUB"]
                    .iter()
                    .any(|e| regular(&path.with_extension(e), large))
        }
        "sub" => {
            regular(path, large)
                && ["idx", "IDX"]
                    .iter()
                    .any(|e| regular(&path.with_extension(e), small))
        }
        _ => false,
    }
}
pub(crate) fn belongs_to_sibling(path: &Path, longer: &HashSet<String>) -> bool {
    path.file_name()
        .and_then(|s| s.to_str())
        .is_none_or(|name| {
            name.match_indices(['.', '-'])
                .any(|(i, _)| longer.contains(&name[..i]))
        })
}

// Classify only the suffix after the matching video stem. Chinese takes
// precedence over other languages on bilingual tracks.
pub(crate) fn chinese(name: &str) -> &'static str {
    let name = name.to_ascii_lowercase();
    let mut other = false;
    for word in name.split(|c: char| !c.is_alphanumeric()) {
        if matches!(
            word,
            "zh" | "zho"
                | "chi"
                | "cmn"
                | "yue"
                | "chs"
                | "cht"
                | "sc"
                | "tc"
                | "chinese"
                | "gb"
                | "big5"
                | "简体"
                | "簡體"
                | "繁体"
                | "繁體"
                | "中文"
                | "简中"
                | "簡中"
                | "繁中"
                | "简体中文"
                | "簡體中文"
                | "繁体中文"
                | "繁體中文"
                | "中英"
                | "中英双语"
                | "中英雙語"
                | "中日"
                | "中日双语"
                | "中日雙語"
        ) {
            return "yes";
        }
        other |= matches!(
            word,
            "en" | "eng"
                | "ja"
                | "jpn"
                | "ko"
                | "kor"
                | "fr"
                | "fra"
                | "fre"
                | "de"
                | "deu"
                | "ger"
                | "es"
                | "spa"
                | "ru"
                | "rus"
        );
    }
    if other { "no" } else { "unknown" }
}

// Index stems once. A subtitle is assigned only to the longest matching video stem.
pub(super) fn index(files: &[File], captions: Vec<PathBuf>) -> HashMap<String, &'static str> {
    let mut stems: HashMap<_, Vec<_>> = HashMap::new();
    for f in files {
        stems
            .entry(Path::new(&f.path).with_extension(""))
            .or_default()
            .push(&f.path);
    }
    let mut result = HashMap::new();
    for path in captions {
        let Some(dir) = path.parent() else { continue };
        let Some(name) = path.file_name().and_then(|v| v.to_str()) else {
            continue;
        };
        let base = if folder(dir) {
            dir.parent().unwrap_or(dir)
        } else {
            dir
        };
        for (i, _) in name.rmatch_indices('.') {
            let Some(videos) = stems.get(&base.join(&name[..i])) else {
                continue;
            };
            let language = chinese(&name[i + 1..]);
            for video in videos {
                let status = result.entry((*video).clone()).or_insert("no");
                if language == "yes" || (*status == "no" && language == "unknown") {
                    *status = language
                }
            }
            break;
        }
    }
    result
}
