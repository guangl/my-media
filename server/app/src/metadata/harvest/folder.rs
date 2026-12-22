// Adapted for MyMedia from guangl/collect-metadata 4552833 (Apache-2.0).
use std::{borrow::Cow, cell::OnceCell, collections::HashMap, sync::LazyLock};

use regex::Regex;
use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

use super::{MediaKind, collect::Identifier};
struct BatchItemInput {
    kind: MediaKind,
    query: String,
    source_files: Vec<String>,
}

pub const MAX_FOLDER_FILES: usize = 30_000;
const MAX_PATH_BYTES: usize = 6 * 1024 * 1024;
const MAX_WORKS: usize = 2_000;

#[derive(Serialize)]
pub struct FolderBatchResult {
    pub id: Option<i64>,
    pub works: usize,
    pub files: usize,
    pub skipped: usize,
    pub unrecognized: Vec<String>,
}

#[derive(Serialize)]
pub struct FolderWorkPreview {
    pub kind: MediaKind,
    pub query: String,
    pub file_count: usize,
    pub source_files: Vec<String>,
}

#[derive(Serialize)]
pub struct FolderPreview {
    pub works: Vec<FolderWorkPreview>,
    pub files: usize,
    pub skipped: usize,
    pub unrecognized: Vec<String>,
}

pub fn preview_folder(paths: Vec<String>) -> Result<FolderPreview, String> {
    let (items, info) = classify_paths(paths)?;
    Ok(FolderPreview {
        works: items
            .into_iter()
            .map(|item| FolderWorkPreview {
                kind: item.kind,
                query: item.query,
                file_count: item.source_files.len(),
                source_files: item.source_files,
            })
            .collect(),
        files: info.files,
        skipped: info.skipped,
        unrecognized: info.unrecognized,
    })
}

fn pattern(value: &str) -> Regex {
    Regex::new(value).expect("folder naming pattern")
}

static EPISODE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)(^|[ ._\[\](\)-])(?:s\d{1,3}[ ._-]*e\d{1,4}|\d{1,2}x\d{1,4}|第\s*[0-9一二三四五六七八九十百零两]+\s*(?:集|话|話))",
    )
});
static SEASON: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)^(?:season[ ._-]*\d{1,3}|s\d{1,3}|第\s*[0-9一二三四五六七八九十零两]+\s*季|specials?|特别篇|特別篇)$",
    )
});
static YEAR: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(^|[\s.(\[_-])((?:19[0-9]|20[0-3])[0-9])($|[\s.)\]_-])"));
static TRAILING_YEAR: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^(.*?) \(((?:19[0-9]|20[0-3])[0-9])\)$"));
static ID: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)\b(tmdb|bangumi)(?:id)?[-_:= ]+([1-9][0-9]{0,9})\b"));
static NUMBERED_AV: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)^\s*([a-z]{2,8})[-_－]([0-9]{3,6})(?:$|[^a-z0-9])"));
static COMPACT_AV: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^([A-Z]{2,8})([0-9]{3,6})(?:$|[^A-Za-z0-9])"));
static LEADING_TAG: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^\s*(?:\[([^\]]+)\]|【([^】]+)】)\s*"));
static RELEASE_TAG: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)^(?:bd|dvd|web|chs|cht|sc|tc|jp|jpn|eng|multi|简体|繁体|简繁|简中|繁中|中文字幕|简繁内封)$",
    )
});
static RELEASING: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)(?:^|[ ._\[\](\)【】-])(?:[248]k|(?:480|576|720|1080|1440|2160|4320)[pi]|web[ ._-]?(?:dl|rip)|blu[ ._-]?ray|b[dr]rip|hdrip|remux|hdtv|dvdrip|x26[45]|h[ .]?26[45]|hevc|av1|hdr10|hdr|dolby[ .]?vision|10bit|[57][.]1|aac|dts|atmos|proper|repack|sample|trailer|cd[0-9]|disc[0-9])(?:$|[^a-z0-9])",
    )
});

fn classify_paths(paths: Vec<String>) -> Result<(Vec<BatchItemInput>, FolderBatchResult), String> {
    if paths.len() > MAX_FOLDER_FILES
        || paths.iter().map(String::len).sum::<usize>() > MAX_PATH_BYTES
    {
        return Err("文件夹太大。请选择包含 30,000 个以内文件的子目录。".into());
    }
    let mut items: Vec<BatchItemInput> = Vec::new();
    let mut groups = HashMap::new();
    let mut files = 0;
    let mut skipped = 0;
    let mut unrecognized = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut last_parent = String::new();
    let mut directory = DirectoryName::default();
    let mut paths = paths;
    paths.sort_unstable();
    for value in paths {
        let path = value.replace('\\', "/");
        let parts = path.split('/').collect::<Vec<_>>();
        if path.len() > 4096
            || path.contains('\0')
            || parts.iter().any(|part| matches!(*part, "" | "." | ".."))
            || parts
                .first()
                .is_some_and(|part| part.as_bytes().get(1) == Some(&b':'))
        {
            return Err("只接受所选文件夹里的相对文件路径。".into());
        }
        if !seen.insert(path.clone()) {
            continue;
        }
        let (directories, filename) = parts.split_at(parts.len() - 1);
        let Some((stem, ext)) = filename[0].rsplit_once('.') else {
            skipped += 1;
            continue;
        };
        if !video_extension(ext)
            || parts.iter().any(|part| part.starts_with('.'))
            || extra(stem)
            || directories.iter().any(|part| extra(part))
        {
            skipped += 1;
            continue;
        }
        let parent = &path[..path.len() - filename[0].len()];
        if parent != last_parent {
            parent.clone_into(&mut last_parent);
            directory = DirectoryName::from_parts(directories);
        }
        let Some((kind, query)) = directory.identify(directories, stem) else {
            skipped += 1;
            if unrecognized.len() < 20 {
                unrecognized.push(path);
            }
            continue;
        };
        let key = (kind.code(), query.nfkc().collect::<String>().to_lowercase());
        let index = *groups.entry(key).or_insert_with(|| {
            let index = items.len();
            items.push(BatchItemInput {
                kind,
                query,
                source_files: Vec::new(),
            });
            index
        });
        items[index].source_files.push(path);
        files += 1;
    }
    if items.len() > MAX_WORKS {
        return Err("文件夹识别出超过 2,000 部作品。请选择更小的子目录。".into());
    }
    let info = FolderBatchResult {
        id: None,
        works: items.len(),
        files,
        skipped,
        unrecognized,
    };
    Ok((items, info))
}

fn video_extension(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mkv"
            | "mp4"
            | "avi"
            | "mov"
            | "m4v"
            | "wmv"
            | "ts"
            | "m2ts"
            | "webm"
            | "mpg"
            | "mpeg"
            | "vob"
            | "flv"
            | "rmvb"
            | "iso"
            | "ogv"
            | "3gp"
    )
}

fn extra(value: &str) -> bool {
    let lowercase = value.to_ascii_lowercase();
    matches!(
        lowercase.as_str(),
        "sample"
            | "samples"
            | "trailer"
            | "trailers"
            | "backdrops"
            | "theme-music"
            | "behind the scenes"
            | "deleted scenes"
            | "interviews"
            | "extras"
            | "featurettes"
            | "预告片"
            | "花絮"
            | "@eadir"
    ) || [".sample", "-sample", ".trailer", "-trailer"]
        .iter()
        .any(|ending| lowercase.ends_with(ending))
}

#[derive(Default)]
struct DirectoryName {
    season: bool,
    work_index: Option<usize>,
    catalog: OnceCell<Option<String>>,
    title: OnceCell<Option<(String, Option<u16>)>>,
}

impl DirectoryName {
    fn from_parts(dirs: &[&str]) -> Self {
        let season_dir = dirs.iter().rposition(|part| SEASON.is_match(part));
        let last_dir = dirs.len().checked_sub(1);
        let work_index = season_dir
            .and_then(|position| position.checked_sub(1))
            .or(last_dir.filter(|index| Some(*index) != season_dir));
        Self {
            season: season_dir.is_some(),
            work_index,
            ..Self::default()
        }
    }

    fn identify(&self, dirs: &[&str], raw_stem: &str) -> Option<(MediaKind, String)> {
        let work_dir = self.work_index.map(|index| dirs[index]);
        let catalog = catalog_query(raw_stem).or_else(|| {
            self.catalog
                .get_or_init(|| work_dir.and_then(catalog_query))
                .clone()
        });
        let directory_title = || {
            self.title
                .get_or_init(|| {
                    work_dir
                        .and_then(|dir| clean_title(&release_title(dir)))
                        .filter(|(name, _)| !generic_file(name))
                })
                .as_ref()
        };
        if self.season {
            if let Some(query) = catalog {
                return Some((MediaKind::Series, query));
            }
            if let Some(title) = directory_title() {
                return Some((MediaKind::Series, title_query(title.clone())));
            }
        }
        let stem = release_title(raw_stem);
        let episode = EPISODE.find(&stem);
        let series = self.season || episode.is_some();
        let kind = if series {
            MediaKind::Series
        } else {
            MediaKind::Movie
        };
        if let Some(query) = catalog {
            return Some((kind, query));
        }
        // Season and episode markers take precedence over a release code inside the show name.
        if !series
            && let Some(code) =
                av_code(&stem).or_else(|| dirs.last().and_then(|dir| av_code(&release_title(dir))))
        {
            return Some((MediaKind::Av, code));
        }
        let title_stem = episode.map_or(stem.as_ref(), |marker| &stem[..marker.start()]);
        let name = clean_title(title_stem).filter(|(name, _)| !generic_file(name));
        let title = if let Some((name, year)) = name {
            let year = year.or_else(|| {
                directory_title()
                    .filter(|(title, _)| title.eq_ignore_ascii_case(&name))
                    .and_then(|(_, year)| *year)
            });
            (name, year)
        } else {
            directory_title()?.clone()
        };
        Some((kind, title_query(title)))
    }
}

fn title_query((name, year): (String, Option<u16>)) -> String {
    match year {
        Some(year) => format!("{name} ({year})"),
        None => name,
    }
}

fn generic_file(value: &str) -> bool {
    value
        .chars()
        .all(|c| c.is_ascii_digit() || c.is_whitespace())
        || matches!(
            value.to_ascii_lowercase().as_str(),
            "video"
                | "movie"
                | "film"
                | "films"
                | "media"
                | "movies"
                | "series"
                | "tv"
                | "tv shows"
                | "root"
                | "stream"
                | "video ts"
                | "bdmv"
                | "媒体目录"
                | "电影"
                | "动画电影"
                | "剧集"
                | "电视剧"
                | "动漫"
        )
}

// Private libraries can have a site watermark before the identifier.
// Consume whole special formats so FC2-PPV-123456 is never also PPV-123456.
pub(super) fn private_number(stem: &str) -> Result<Option<String>, ()> {
    let normalized = Identifier::normalized_filename(without_site(stem));
    let mut rest = normalized.as_str();
    let mut result = None;
    while !rest.is_empty() {
        rest = rest.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
        if rest.is_empty() {
            break;
        }
        let candidate = Identifier::special_prefix(rest).or_else(|| {
            let found = NUMBERED_AV
                .captures(rest)
                .or_else(|| COMPACT_AV.captures(rest))?;
            if year_digits(&found[2])
                || matches!(
                    &found[1],
                    "HEVC" | "AVC" | "AAC" | "WEB" | "HD" | "DVD" | "TMDB" | "DTS" | "HDR"
                )
            {
                return None;
            }
            Some((format!("{}-{}", &found[1], &found[2]), found.get(2)?.end()))
        });
        if let Some((code, len)) = candidate {
            if result.as_ref().is_some_and(|previous| previous != &code) {
                return Err(());
            }
            result = Some(code);
            rest = &rest[len..];
        } else {
            rest = rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric());
        }
    }
    Ok(result)
}

pub(super) fn without_site(stem: &str) -> &str {
    if let Some((site, name)) = stem.strip_prefix('[').and_then(|s| s.split_once("]@"))
        && site.contains('.')
        && site
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'))
    {
        return name;
    }
    stem
}

pub(super) fn av_code(stem: &str) -> Option<String> {
    if let Some(code) = Identifier::special_filename(stem) {
        return Some(code);
    }
    if let Some(found) = NUMBERED_AV.captures(stem) {
        let digits = &found[2];
        if !year_digits(digits) {
            return Some(format!("{}-{digits}", found[1].to_ascii_uppercase()));
        }
    }
    let found = COMPACT_AV.captures(stem)?;
    let digits = &found[2];
    (!year_digits(digits)).then(|| format!("{}-{digits}", &found[1]))
}

fn year_digits(value: &str) -> bool {
    matches!(value.parse::<u16>(), Ok(1900..=2039)) && value.len() == 4
}

pub(super) fn catalog_query(stem: &str) -> Option<String> {
    let matches = ID.captures(stem)?;
    let id = matches.get(2)?.as_str();
    if matches[1].eq_ignore_ascii_case("bangumi") {
        super::providers::media::bangumi::id(id).map(|id| format!("bangumi:{id}"))
    } else {
        id.parse::<i32>().ok().map(|id| format!("tmdb:{id}"))
    }
}

fn release_title(stem: &str) -> Cow<'_, str> {
    let mut tail = stem;
    let mut title = None;
    let mut year = None;
    let mut has_release_tags = false;
    while let Some(tag) = LEADING_TAG.captures(tail) {
        tail = &tail[tag.get(0).expect("matched tag").end()..];
        let value = tag
            .get(1)
            .or_else(|| tag.get(2))
            .expect("tag content")
            .as_str()
            .trim();
        if year_digits(value) {
            year = Some(value);
        } else if RELEASE_TAG.is_match(value)
            || RELEASING
                .find(value)
                .is_some_and(|marker| marker.start() == 0)
            || catalog_query(value).is_some()
        {
            has_release_tags |= title.is_some();
        } else if !has_release_tags && !generic_file(value) {
            // In an all-bracket release, the title usually follows the group name.
            title = Some(value);
            year = None;
        }
    }
    let Some(title) = title else {
        return Cow::Borrowed(tail);
    };
    let suffix = before_release_info(tail)
        .trim_matches([' ', '.', '_', '-', '[', ']', '【', '】', '(', ')']);
    let suffix_year = year_digits(suffix).then_some(suffix);
    if suffix.is_empty() || suffix_year.is_some() {
        return suffix_year.or(year).map_or(Cow::Borrowed(title), |year| {
            format!("{title} ({year})").into()
        });
    }
    Cow::Borrowed(tail)
}

fn before_release_info(stem: &str) -> &str {
    RELEASING
        .find(stem)
        .map_or(stem, |marker| &stem[..marker.start()])
}

fn clean_title(stem: &str) -> Option<(String, Option<u16>)> {
    let stem = before_release_info(stem);
    let candidate_year = YEAR
        .captures_iter(stem)
        .filter_map(|found| found.get(2))
        .filter(|year| {
            !stem[..year.start()]
                .trim_matches([' ', '.', '_', '-', '[', '('])
                .is_empty()
        })
        .filter(|year| {
            !stem[year.end()..]
                .trim_matches([' ', '.', '_', '-', ']', ')'])
                .chars()
                .any(char::is_alphanumeric)
        })
        .last();
    let (stem, year) = candidate_year.map_or((stem, None), |found| {
        (&stem[..found.start()], found.as_str().parse().ok())
    });
    let name = stem
        .trim_matches([' ', '.', '_', '-', '[', ']', '【', '】', '(', ')', '{', '}'])
        .replace(['.', '_'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (name.chars().count() <= 160 && name.chars().any(char::is_alphanumeric)).then_some((name, year))
}

pub(super) fn split_search_year(query: &str) -> (&str, Option<u16>) {
    if let Some(found) = TRAILING_YEAR.captures(query) {
        let name = found.get(1).expect("title capture").as_str();
        (name, found[2].parse().ok())
    } else {
        (query, None)
    }
}

#[cfg(test)]
mod tests;
