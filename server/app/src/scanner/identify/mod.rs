use super::discs;
use regex::Regex;
use std::path::Path;
use std::sync::LazyLock;

static EP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?ix)(?:^|[\s._\[\-])(?:s([0-9]{1,3})[ ._-]*e|(?:ep?|第)\s*|(sp|ova|oad)[. _-]*)([0-9]{1,4})(?:[集话話]|\b|_)").unwrap()
});
static NUM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^| - |\[)([0-9]{1,3})(?:\]|$| )").unwrap());
static SEASON: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:s(?:eason)?\s*|第)([0-9]{1,3})季?$").unwrap());
static YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[\s.(\[])(19[0-9]{2}|20[0-9]{2})(?:\b|_)").unwrap());
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)[\s._\-\[]+(?:2160p|1080p|720p|4k|web-dl|bluray|x26[45]|hevc|tmdb(?:id)?[-=]).*$",
    )
    .unwrap()
});
static GROUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[[^]]+\]\s*").unwrap());

pub(super) fn identify(path: &Path, root: &Path, kind: &str) -> (String, String, String, String) {
    if let Some(disc) = discs::chapter(path) {
        return disc;
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut title = GROUP.replace(&stem, "").to_string();
    let mut season = String::new();
    let mut episode = String::new();
    let mut parent = path.parent().filter(|p| *p != root);
    let folder = |p: &Path| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    if kind != "movie" {
        if let Some(dir) = parent {
            let name = folder(dir);
            if let Some(c) = SEASON.captures(&name) {
                season = c[1].parse::<u32>().unwrap().to_string();
                parent = dir.parent().filter(|p| *p != root);
            } else if name.eq_ignore_ascii_case("specials") || name == "特别篇" {
                season = "0".into();
                parent = dir.parent().filter(|p| *p != root);
            }
        }
        if let Some(c) = EP.captures(&title) {
            if c.get(2).is_some() {
                season = "0".into()
            } else if let Some(s) = c.get(1) {
                season = s.as_str().parse::<u32>().unwrap().to_string()
            }
            episode = c[3].parse::<u32>().unwrap().to_string();
            title.truncate(c.get(0).unwrap().start());
        } else if let Some(c) = NUM.captures(&title) {
            episode = c[1].parse::<u32>().unwrap().to_string();
            title.truncate(c.get(0).unwrap().start());
        }
        if !episode.is_empty() && season.is_empty() {
            season = "1".into()
        }
        if title.trim().is_empty()
            && let Some(dir) = parent
        {
            title = folder(dir)
        }
    }
    let mut year = String::new();
    if let Some(c) = YEAR.captures(&title)
        && c.get(0).unwrap().start() > 0
    {
        year = c[1].into();
        title.truncate(c.get(0).unwrap().start());
    }
    title = TAG
        .replace(&title, "")
        .trim_matches(['.', ' ', '_', '-', '[', ']'])
        .replace(['.', '_'], " ");
    if title.is_empty() {
        title = stem.into_owned()
    }
    (title, season, episode, year)
}

#[cfg(test)]
mod tests;
