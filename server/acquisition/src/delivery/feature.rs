//! Identify one feature without using file size as a tie-breaker.
use super::{AMBIGUOUS, filter_sample, inspect, probe, stem, video};
use crate::{Result, num, s};
use regex::Regex;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};
use unicode_normalization::UnicodeNormalization;

const TOO_LONG: &str = "附片时长或体积接近正片，需人工确认";
const LABELS: &str = r"extras?|trailers?|teasers?|promos?|previews?|featurettes?|behind[ ._-]*the[ ._-]*scenes|making[ ._-]*of|deleted[ ._-]*scenes?|interviews?|bloopers?|outtakes?|movie[ ._-]*manner|pv|cm|ncop|nced|花絮|幕[后後](?:花絮|制作|製作)?|[预預]告(?:片|編)?|宣[传傳]片|特[报報]|(?:[映影]像)?特典|番宣|メイキング|舞台挨拶|劇場マナー";
static DIRECTORY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r"(?i)^(?:bonus(?:[ ._-]*(?:features?|material))?|special[ ._-]*features|{LABELS})(?:[ ._-]*[0-9]+)?$")).unwrap()
});
static CLIP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)(?:^|[^a-z0-9])(?:{LABELS})(?:[ ._-]*(?:vol|no|v)?[0-9]{{1,3}})?(?:$|[^a-z0-9])"
    ))
    .unwrap()
});

fn words(raw: &str) -> String {
    raw.nfkc()
        .collect::<String>()
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn supplementary(base: &Path, path: &Path, show: &Value) -> bool {
    let parent = path
        .strip_prefix(base)
        .expect("enumerated under stage")
        .parent()
        .expect("file has parent");
    if parent
        .iter()
        .any(|dir| DIRECTORY.is_match(&dir.to_string_lossy().nfkc().collect::<String>()))
    {
        return true;
    }
    // A title such as "Trailer Park Boys" is not a trailer. Match the
    // additional release labels after removing the actual catalogue title.
    let mut name = words(&stem(path));
    for field in ["title", "originalTitle", "_english"] {
        let title = words(s(&show[field]));
        if !title.is_empty() {
            name = name.replacen(&title, " ", 1);
        }
    }
    CLIP.is_match(&name)
}

pub(super) fn filter(show: &Value, base: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    let mut clips = Vec::new();
    paths.retain(|path| {
        if !supplementary(base, path, show) {
            return true;
        }
        if video(path) {
            clips.push(path.clone());
        }
        false
    });
    if show["kind"] != "anime" {
        filter_sample(base, paths)?;
    }
    if clips.is_empty() {
        return Ok(());
    }
    let features = paths.iter().filter(|p| video(p)).collect::<Vec<_>>();
    let [main] = features.as_slice() else {
        return Err(AMBIGUOUS);
    };
    if clips.len() > 32 {
        return Err(AMBIGUOUS);
    }
    let feature = probe(main)?;
    let seconds = feature["duration"].as_f64().unwrap();
    let size = num(&feature["size"]);
    for path in clips {
        let clip = inspect(&path, false)?;
        let duration = clip["duration"].as_f64().unwrap();
        if duration > 1800.
            || duration * 2. >= seconds
            || num(&clip["size"]).saturating_mul(2) >= size
        {
            return Err(TOO_LONG);
        }
    }
    Ok(())
}
