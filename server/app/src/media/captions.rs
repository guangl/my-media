use super::files::File;
use crate::db::{self, uuid};
use ferrous_opencc::{OpenCC, config::BuiltinConfig};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub(crate) fn review_frames(duration: f64) -> usize {
    if duration >= 180.0 { 36 } else { 6 }
}

pub(crate) fn simplified(text: &str, ass: bool) -> String {
    static CC: LazyLock<OpenCC> =
        LazyLock::new(|| OpenCC::from_config(BuiltinConfig::T2s).expect("embedded T2S"));
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{[^}]*\}|<[^>]*>").unwrap());
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let mut start = 0;
        if ass {
            let Some((offset, _)) = line.match_indices(',').nth(8).filter(|_| {
                line.get(..9)
                    .is_some_and(|s| s.eq_ignore_ascii_case("Dialogue:"))
            }) else {
                out.push_str(line);
                continue;
            };
            start = offset + 1;
            out.push_str(&line[..start]);
        }
        while let Some(tag) = TAG.find_at(line, start) {
            out.push_str(&CC.convert(&line[start..tag.start()]));
            out.push_str(tag.as_str());
            start = tag.end();
        }
        out.push_str(&CC.convert(&line[start..]));
    }
    out
}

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
pub(crate) fn script_tag(title: &str) -> Option<&'static str> {
    if ["简日", "簡日", "简英", "簡英"]
        .iter()
        .any(|s| title.contains(s))
    {
        Some("zh-Hans")
    } else if title.contains("繁日") || title.contains("繁英") {
        Some("zh-Hant")
    } else {
        None
    }
}

pub(crate) fn chinese(name: &str) -> &'static str {
    if script_tag(name).is_some() {
        return "yes";
    }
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
                | "jap"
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
pub(crate) fn index(
    files: &[File],
    captions: Vec<PathBuf>,
    imports: &mut Vec<(String, PathBuf, String)>,
) -> HashMap<String, &'static str> {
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
            if videos.len() == 1
                && (language != "unknown" || !name[i + 1..].contains('.'))
                && (supported(&path)
                    || path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("sup")))
            {
                imports.push((videos[0].clone(), path.clone(), name[i + 1..].to_owned()));
            }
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

// Resolve the configured data root once per operation. Neither sub nor the
// per-file directory may redirect reads or writes outside the data root.
pub(crate) fn managed_root(create: bool) -> Option<PathBuf> {
    let root = db::data().canonicalize().ok()?;
    let shared = directory(root.join("shared"), create)?;
    let subtitles = directory(shared.join("subtitles"), create)?;
    directory(subtitles.join("active"), create)
}

pub(crate) fn directory(path: PathBuf, create: bool) -> Option<PathBuf> {
    if create
        && let Err(error) = fs::create_dir(&path)
        && error.kind() != std::io::ErrorKind::AlreadyExists
    {
        return None;
    }
    path.symlink_metadata().ok()?.is_dir().then_some(path)
}

pub(crate) fn managed_dir(root: &Path, id: &str, create: bool) -> Option<PathBuf> {
    if !uuid(id) {
        return None;
    }
    directory(root.join(id), create)
}

pub(crate) fn merge_managed(status: &mut HashMap<String, &'static str>, path: &str, dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let file = entry.path();
        let text = supported(&file)
            && file
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && (1..=8 << 20).contains(&m.len()));
        if !text && !bitmap(&file) {
            continue;
        }
        if let Some(name) = file.file_name().and_then(|n| n.to_str()) {
            let language = chinese(name);
            let previous = status.entry(path.to_owned()).or_insert("no");
            if language == "yes" || *previous == "no" {
                *previous = language;
            }
            if *previous == "yes" {
                break;
            }
        }
    }
}
