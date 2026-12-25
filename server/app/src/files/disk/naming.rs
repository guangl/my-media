use super::super::Item;
use super::{changed, failed};
use crate::db::{Result, invalid};
use regex::Regex;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

pub(super) fn component(value: &str) -> Result<&str> {
    if value.trim().is_empty()
        || value.starts_with('.')
        || value.contains(['/', '\\'])
        || value.chars().any(char::is_control)
        || value.len() > 255
    {
        return Err(invalid("文件名或模板无效"));
    }
    Ok(value)
}
pub(crate) fn validate_template(naming: &str) -> Result<()> {
    let length = naming.len();
    let flat = naming.starts_with("{flat}");
    if flat && naming.contains('/') {
        return Err(invalid("平铺命名不能包含目录"));
    }
    let naming = naming.strip_prefix("{flat}").unwrap_or(naming);
    if length > 200 || !naming.contains("{title}") || naming.split('/').count() > 6 {
        return Err(invalid("命名规则需包含 {title}，最多六层、200 字节"));
    }
    for part in naming.split('/') {
        component(part.trim())?;
        expand(part, |_| "x")?;
    }
    Ok(())
}

// Do not expand braces or path separators contributed by metadata.
fn expand<'a>(mut part: &str, value: impl Fn(&str) -> &'a str) -> Result<String> {
    let mut out = String::new();
    while let Some((literal, rest)) = part.split_once('{') {
        let Some((key, tail)) = rest.split_once('}') else {
            return Err(invalid("命名字段缺少右括号"));
        };
        if literal.contains('}')
            || !matches!(
                key,
                "title" | "year" | "season" | "episode" | "quality" | "group" | "tags" | "clean"
            )
        {
            return Err(invalid("未知命名字段"));
        }
        out.push_str(literal);
        out.push_str(value(key));
        part = tail;
    }
    if part.contains('}') {
        return Err(invalid("命名字段缺少左括号"));
    }
    out.push_str(part);
    Ok(out)
}

pub(in crate::files) fn destination(item: &Item, dir: &Path, intake: bool) -> Result<PathBuf> {
    validate_template(&item.naming)?;
    let flat = item.naming.starts_with("{flat}");
    if flat && intake && item.preserve_stem {
        let stem = crate::metadata::harvest::private_intake_stem(&item.path).ok_or_else(changed)?;
        return Ok(dir.join(component(&stem)?));
    }
    if flat && item.root.ends_with(".private-video") {
        let stem = item
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(changed)?;
        let name = crate::metadata::harvest::private_flat_stem(stem);
        return Ok(dir.join(component(name)?));
    }
    let title = component(&item.title)?;
    let original = item
        .path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(changed)?;
    let group = original
        .strip_prefix('[')
        .and_then(|s| s.split_once(']'))
        .map_or("", |(g, _)| g);
    let mut tags = Vec::new();
    for tag in original.split(['.', ' ', '[', ']', '_']) {
        let lower = tag.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "4k" | "8k"
                | "2160p"
                | "1080p"
                | "720p"
                | "480p"
                | "hdr"
                | "hdr10"
                | "av1"
                | "hevc"
                | "x264"
                | "x265"
                | "h264"
                | "h265"
        ) && !tags.iter().any(|t: &&str| t.eq_ignore_ascii_case(tag))
        {
            tags.push(tag);
        }
    }
    let joined = tags.join(".");
    let render = |part: &str| {
        expand(part, |key| match key {
            "title" => title,
            "year" => &item.year,
            "season" => &item.season,
            "episode" => &item.episode,
            "quality" => &item.quality,
            "group" => group,
            "tags" => &joined,
            _ => "",
        })
    };
    let mut parent = dir.to_owned();
    let name = if let Some(name) = item.naming.strip_prefix("{flat}") {
        name
    } else if let Some((folders, name)) = item.naming.rsplit_once('/') {
        for folder in folders.split('/') {
            let part = render(folder)?;
            if part.trim().is_empty() && folder == "{season}" && item.season.is_empty() {
                continue;
            }
            parent.push(component(part.trim())?);
        }
        name
    } else {
        parent.push(title);
        if !item.season.is_empty() {
            parent.push(component(&format!("Season {}", item.season))?);
        }
        &item.naming
    };
    let mut stem = render(name)?;
    component(stem.trim())?;
    if flat && !item.episode.is_empty() {
        // A release year may be present only on the original work folder.
        let year = if item.year.is_empty() {
            item.path
                .strip_prefix(&item.root)
                .ok()
                .and_then(Path::parent)
                .and_then(|p| {
                    p.iter().rev().find_map(|v| {
                        let suffix = v
                            .to_str()?
                            .strip_prefix(title)?
                            .trim_start()
                            .strip_prefix('(')?;
                        let (y, rest) = suffix.split_once(')')?;
                        (y.len() == 4
                            && y.bytes().all(|b| b.is_ascii_digit())
                            && (rest.is_empty()
                                || rest
                                    .trim_start()
                                    .to_ascii_lowercase()
                                    .starts_with("[tmdbid=")))
                        .then_some(y)
                    })
                })
                .unwrap_or_default()
        } else {
            &item.year
        };
        if !year.is_empty() && !name.contains("{year}") && !stem.ends_with(&format!("({year})")) {
            stem.push_str(&format!(" ({year})"));
        }
        if !intake
            && let Some(id) = crate::metadata::tmdb_hint(
                item.path.to_str().ok_or_else(changed)?,
                item.root.to_str().ok_or_else(changed)?,
            )
            && !stem.to_ascii_lowercase().contains("[tmdbid=")
        {
            stem.push_str(&format!(" [tmdbid={id}]"));
        }
    }
    if flat && !item.episode.is_empty() && !name.contains("{episode}") {
        if item.season.is_empty() {
            return Err(invalid("缺少季号，无法平铺剧集"));
        }
        stem.push_str(&format!(".S{:0>2}E{:0>2}", item.season, item.episode));
    } else if !item.episode.is_empty() && !name.contains("{episode}") {
        stem.push_str(&format!(".S{}E{}", item.season, item.episode));
    }
    if !(flat && item.episode.is_empty())
        && !["{group}", "{tags}", "{clean}"]
            .iter()
            .any(|token| item.naming.contains(token))
    {
        if !group.is_empty() {
            stem = format!("[{group}] {stem}");
        }
        for tag in tags {
            if !stem.to_lowercase().contains(&tag.to_ascii_lowercase()) {
                stem.push('.');
                stem.push_str(tag);
            }
        }
    }
    Ok(parent.join(component(stem.trim())?))
}

// Only reuse a unique real directory. Never descend into a symlink during discovery.
fn existing_dir(parent: &Path, default: &str, matches: impl Fn(&str) -> bool) -> Result<PathBuf> {
    let mut found = None;
    if parent.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        for entry in fs::read_dir(parent).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !matches(name) {
                continue;
            }
            if !entry.file_type().map_err(failed)?.is_dir() || found.is_some() {
                return Err(invalid("目录匹配不唯一或目标不可用，请手动整理"));
            }
            found = Some(parent.join(component(name)?));
        }
    }
    Ok(found.unwrap_or(parent.join(component(default)?)))
}

pub(super) fn season_directory(
    item: &Item,
    root: &Path,
    title: &str,
    season: u32,
) -> Result<PathBuf> {
    static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.+?)\s*\((\d{4})\)$").unwrap());
    static SEASON: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^(?:season\s*|s|第)(\d{1,3})季?$").unwrap());
    let show = existing_dir(root, title, |s| {
        s.eq_ignore_ascii_case(title)
            || (item.year.is_empty()
                && YEAR
                    .captures(s)
                    .is_some_and(|c| c[1].eq_ignore_ascii_case(title)))
    })?;
    existing_dir(&show, &format!("Season {season:02}"), |s| {
        (season == 0 && (s.eq_ignore_ascii_case("specials") || s == "特别篇"))
            || SEASON
                .captures(s)
                .is_some_and(|c| c[1].parse() == Ok(season))
    })
}
