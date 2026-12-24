use super::{Action, File, Item, Plan};
use crate::{
    db::{Result, invalid},
    library, playback, scanner, shelf,
};
use regex::Regex;
use rustix::fs::{
    AtFlags, Mode, OFlags, RenameFlags, linkat, mkdirat, openat, renameat_with, statat, unlinkat,
};
use rustix::io::Errno;
use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::LazyLock,
};

fn failed<T>(_: T) -> connectrpc::ConnectError {
    invalid("文件不可用或权限不足，操作已中止")
}
fn changed() -> connectrpc::ConnectError {
    invalid("文件或目录已变化，请重新预览")
}

fn regular(path: &Path) -> Result<fs::Metadata> {
    let m = path.symlink_metadata().map_err(failed)?;
    if !m.is_file() || path.canonicalize().map_err(failed)? != path {
        return Err(changed());
    }
    Ok(m)
}

fn component(value: &str) -> Result<&str> {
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

pub(super) fn destination(item: &Item, dir: &Path, intake: bool) -> Result<PathBuf> {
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

// Only attach files carrying the exact suffix emitted by track extraction.
pub(super) fn extracted(suffix: &str) -> bool {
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
        && shelf::uuid(id)
        && stream
            .strip_prefix(prefix)
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

// Index each shared folder only once per preview, including its subtitle folders.
type Sidecars = HashMap<PathBuf, Vec<(String, PathBuf)>>;
fn index(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut dirs = vec![dir.to_owned()];
    let mut names = Vec::new();
    while let Some(folder) = dirs.pop() {
        for entry in fs::read_dir(&folder).map_err(failed)? {
            let e = entry.map_err(failed)?;
            let kind = e.file_type().map_err(failed)?;
            if kind.is_dir() && folder == dir && scanner::captions::folder(&e.path()) {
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

fn related(item: &Item, include_audio: bool, cache: &mut Sidecars) -> Result<Vec<PathBuf>> {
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
                scanner::video_extension(&ext.to_ascii_lowercase())
                    || ext.eq_ignore_ascii_case("iso")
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
        ) || (include_audio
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
            && (scanner::captions::supported(p) || scanner::captions::bitmap(p))
            && suffix.rsplit_once('.').is_some_and(|(tags, _)| {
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
        let audio = include_audio
            && same_folder
            && suffix.starts_with('.')
            && matches!(
                suffix.rsplit('.').next(),
                Some(
                    "aac"
                        | "m4a"
                        | "ac3"
                        | "eac3"
                        | "dts"
                        | "flac"
                        | "mp3"
                        | "mka"
                        | "wav"
                        | "opus"
                        | "ogg"
                )
            );
        if audio || companion || subtitle || (same_folder && extracted(&suffix)) {
            files.push(p.clone())
        }
    }
    if shared {
        if include_audio && !files.is_empty() {
            return Err(invalid("同名版本共享附件，请先核对归属"));
        }
        files.clear();
    }
    // Never delete or relocate a sidecar owned by a more specific video.
    files.retain(|file| !scanner::captions::belongs_to_sibling(file, &longer));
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

// If a destination mount vanishes, its path may still be writable on
// the underlying volume. Never silently redirect a confirmed operation.
pub(super) fn destination_dir(dest: &Path) -> Result<(PathBuf, u64, u64)> {
    for dir in dest.ancestors().skip(1) {
        match dir.symlink_metadata() {
            Ok(m) if m.is_dir() => return Ok((dir.to_owned(), m.dev(), m.ino())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            _ => return Err(changed()),
        }
    }
    Err(changed())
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

fn season_directory(item: &Item, root: &Path, title: &str, season: u32) -> Result<PathBuf> {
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

pub(super) fn intake(mut items: Vec<Item>, root: usize) -> Result<Vec<File>> {
    let [item] = items.as_mut_slice() else {
        return Err(changed());
    };
    // Keep the original release name inside a series folder, including group and edition.
    item.naming = if item.episode.is_empty() {
        "{flat}{title}{clean}"
    } else {
        "{title}"
    }
    .into();
    build_plan(items, Action::Move, root, true)
}

pub(super) fn plan(items: Vec<Item>, action: Action, root: usize) -> Result<Vec<File>> {
    build_plan(items, action, root, false)
}

fn build_plan(items: Vec<Item>, action: Action, root: usize, intake: bool) -> Result<Vec<File>> {
    let mut out = vec![];
    let mut used = HashSet::new();
    let mut names = HashSet::new();
    let mut cache = Sidecars::new();
    for item in items {
        if !item.valid
            || library::check_root(item.root.to_str().ok_or_else(changed)?).is_none()
            || !item.path.starts_with(&item.root)
            || !scanner::same(item.path.to_str().ok_or_else(changed)?, &item.fingerprint)
        {
            return Err(changed());
        }
        let dest = if action == Action::Delete {
            None
        } else {
            let dir = item
                .roots
                .get(root)
                .and_then(|s| library::check_root(s))
                .ok_or_else(changed)?;
            let mut base = if intake && !item.episode.is_empty() {
                let season = item.season.parse::<u32>().map_err(failed)?;
                let series = if item.year.is_empty() {
                    item.title.clone()
                } else {
                    format!("{} ({})", item.title, item.year)
                };
                let series = component(&series)?;
                let stem = item
                    .path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .ok_or_else(changed)?;
                season_directory(&item, &dir, series, season)?.join(component(stem)?)
            } else {
                destination(&item, &dir, intake)?
            };
            if item.naming.starts_with("{flat}") {
                let ext = item
                    .path
                    .extension()
                    .and_then(|s| s.to_str())
                    .ok_or_else(changed)?;
                let candidate = |base: &Path| {
                    dir.join(format!(
                        "{}.{ext}",
                        base.file_name().unwrap().to_string_lossy()
                    ))
                };
                let target = candidate(&base);
                if target != item.path
                    && (names.contains(&target) || target.try_exists().map_err(failed)?)
                {
                    let short = item.id.chars().take(8).collect::<String>();
                    base = dir.join(component(&format!(
                        "{}.{short}",
                        base.file_name().unwrap().to_string_lossy()
                    ))?);
                }
            }
            Some(base)
        };
        let stem = item.path.file_stem().ok_or_else(changed)?.len();
        for path in related(
            &item,
            intake || (action != Action::Delete && item.naming.starts_with("{flat}")),
            &mut cache,
        )? {
            if !used.insert(path.clone()) {
                return Err(invalid("多个条目共享关联文件，无法安全批处理"));
            }
            let m = regular(&path)?;
            let target = if let Some(base) = &dest {
                let suffix = &path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .ok_or_else(changed)?[stem..];
                let mut text = base.as_os_str().to_owned();
                text.push(suffix);
                let target = PathBuf::from(text);
                if target == path {
                    continue;
                }
                if target.try_exists().map_err(failed)? || !names.insert(target.clone()) {
                    return Err(invalid("目标重名或已存在，未修改文件"));
                }
                Some(target)
            } else {
                None
            };
            out.push(File {
                track: None,
                item: if path == item.path {
                    Some(item.id.clone())
                } else {
                    None
                },
                path,
                destination_dir: target.as_deref().map(destination_dir).transpose()?,
                target,
                bytes: m.len(),
                allocated: Some(m.blocks().saturating_mul(512)),
                links: m.nlink(),
                stamp: scanner::version(&m),
            });
            if out.len() > 5000 {
                return Err(invalid("文件过多，请分批预览"));
            }
        }
    }
    if out.is_empty() {
        return Err(invalid("没有需要变更的文件"));
    }
    Ok(out)
}

// Link, move and delete change the inode's ctime. A second alias would fail
// its stamp check only after the first path had already been modified.
pub(super) fn check_alias(
    action: Action,
    seen: &mut HashSet<(u64, u64)>,
    meta: &fs::Metadata,
) -> Result<()> {
    if action != Action::Copy && !seen.insert((meta.dev(), meta.ino())) {
        return Err(invalid(
            "清单中有多个路径指向同一硬链接文件，请分批操作并重新预览",
        ));
    }
    Ok(())
}

pub(super) fn check_plan(plan: &Plan, protected: &[PathBuf]) -> Result<()> {
    let mut seen = HashSet::new();
    for file in &plan.files {
        let meta = check(file, &plan.roots, protected)?;
        check_alias(plan.action, &mut seen, &meta)?;
    }
    Ok(())
}

fn check(file: &File, roots: &[String], protected: &[PathBuf]) -> Result<fs::Metadata> {
    if !roots
        .iter()
        .any(|r| file.path.starts_with(r) && library::check_root(r).is_some())
    {
        return Err(changed());
    }
    let meta = regular(&file.path)?;
    if scanner::version(&meta) != file.stamp {
        return Err(changed());
    }
    if playback::live::in_use(&file.path) || protected.iter().any(|p| file.path.starts_with(p)) {
        return Err(invalid("文件正在使用或受下载器保护"));
    }
    if let Some(track) = &file.track {
        track.validate(protected)?;
    }
    if let Some(dest) = &file.target {
        let (anchor, dev, ino) = file.destination_dir.as_ref().ok_or_else(changed)?;
        let meta = anchor.symlink_metadata().map_err(failed)?;
        if !dest.starts_with(anchor) || !meta.is_dir() || (meta.dev(), meta.ino()) != (*dev, *ino) {
            return Err(changed());
        }
        let root = roots
            .iter()
            .find(|r| dest.starts_with(r) && library::check_root(r).is_some())
            .ok_or_else(changed)?;
        if protected.iter().any(|p| dest.starts_with(p)) {
            return Err(invalid("目标目录受下载器保护"));
        }
        let mut dir = PathBuf::from(root);
        for part in dest.strip_prefix(root).map_err(failed)?.components() {
            let std::path::Component::Normal(name) = part else {
                return Err(changed());
            };
            dir.push(name);
            match dir.symlink_metadata() {
                Ok(m)
                    if m.is_dir()
                        && dir != *dest
                        && (!dir.starts_with(anchor) || m.dev() == *dev) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                _ => return Err(invalid("目标已存在或路径异常")),
            }
        }
    }
    Ok(meta)
}

const DIR: OFlags = OFlags::DIRECTORY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

// Walk from / without following even intermediate symlinks. Keep the parent
// descriptors alive through publication, including long copies.
pub(super) fn directory(path: &Path) -> Result<fs::File> {
    let mut dir = fs::File::open("/").map_err(failed)?;
    for part in path.strip_prefix("/").map_err(failed)?.components() {
        let std::path::Component::Normal(name) = part else {
            return Err(changed());
        };
        dir = openat(&dir, name, DIR, Mode::empty())
            .map_err(failed)?
            .into();
    }
    Ok(dir)
}

fn target_directory(file: &File, dest: &Path) -> Result<fs::File> {
    let (anchor, dev, ino) = file.destination_dir.as_ref().ok_or_else(changed)?;
    let mut dir = directory(anchor)?;
    let meta = dir.metadata().map_err(failed)?;
    if (meta.dev(), meta.ino()) != (*dev, *ino) {
        return Err(changed());
    }
    for part in dest
        .parent()
        .ok_or_else(changed)?
        .strip_prefix(anchor)
        .map_err(failed)?
        .components()
    {
        let std::path::Component::Normal(name) = part else {
            return Err(changed());
        };
        match mkdirat(&dir, name, Mode::from_raw_mode(0o777)) {
            Ok(()) | Err(Errno::EXIST) => (),
            Err(e) => return Err(failed(e)),
        }
        dir = openat(&dir, name, DIR, Mode::empty())
            .map_err(failed)?
            .into();
        if dir.metadata().map_err(failed)?.dev() != *dev {
            return Err(changed());
        }
    }
    Ok(dir)
}

fn read_at(dir: &fs::File, name: &OsStr) -> Result<fs::File> {
    let fd: fs::File = openat(
        dir,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .map_err(failed)?
    .into();
    if !fd.metadata().map_err(failed)?.is_file() {
        return Err(changed());
    }
    Ok(fd)
}

// A rename or link changes ctime. Compare the still-open original's inode,
// length and mtime with the new entry before allowing any unlink.
fn matches_original(before: &fs::Metadata, after: &fs::Metadata) -> bool {
    (
        before.dev(),
        before.ino(),
        before.len(),
        before.mtime(),
        before.mtime_nsec(),
    ) == (
        after.dev(),
        after.ino(),
        after.len(),
        after.mtime(),
        after.mtime_nsec(),
    )
}

pub(super) fn relocate(
    dir: &fs::File,
    name: &OsStr,
    out: &fs::File,
    target: &OsStr,
    before: &fs::Metadata,
) -> Result<()> {
    renameat_with(dir, name, out, target, RenameFlags::NOREPLACE).map_err(failed)?;
    if !read_at(out, target)
        .and_then(|f| f.metadata().map_err(failed))
        .is_ok_and(|m| matches_original(before, &m))
    {
        // Never overwrite another arrival at the original path.
        renameat_with(out, target, dir, name, RenameFlags::NOREPLACE)
            .map_err(|_| invalid("源文件已变化，恢复失败，请核对目标和 .mymedia- 操作目录"))?;
        return Err(changed());
    }
    Ok(())
}

fn staged<T>(dir: &fs::File, stage: &str, work: impl FnOnce(&fs::File) -> Result<T>) -> Result<T> {
    mkdirat(dir, stage, Mode::RWXU).map_err(failed)?;
    let tmp = openat(dir, stage, DIR, Mode::empty())
        .map_err(failed)?
        .into();
    let result = work(&tmp);
    // Never recursively clean up. An interrupted delete may still contain
    // the only copy of a file. The journal identifies its staging directory.
    unlinkat(dir, stage, AtFlags::REMOVEDIR)
        .map_err(|_| invalid(&format!("请人工核对隐藏目录 {stage} 中的文件")))?;
    result
}

// Re-open the parent from the configured path after journal writes. A
// successful unlink says nothing about a new entry published under that name.
pub(super) fn verify_deleted(plan: &Plan) -> Result<()> {
    for file in &plan.files {
        let parent = directory(file.path.parent().ok_or_else(changed)?)?;
        let name = file.path.file_name().ok_or_else(changed)?;
        match statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => {}
            Err(_) => return Err(invalid("无法核实原路径是否已删除，请检查目录权限")),
            Ok(_) => {
                return Err(invalid(
                    "原路径仍有文件，可能已被重新写入。请核对磁盘，勿直接重试",
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn apply(
    plan: &Plan,
    file: &File,
    protected: &[PathBuf],
    stage: &str,
    output: Option<tempfile::NamedTempFile>,
) -> Result<File> {
    let before = check(file, &plan.roots, protected)?;
    let parent = directory(file.path.parent().ok_or_else(changed)?)?;
    let name = file.path.file_name().ok_or_else(changed)?;
    let mut source = read_at(&parent, name)?;
    if scanner::version(&source.metadata().map_err(failed)?) != file.stamp {
        return Err(changed());
    }
    let mut result = file.clone();
    if let Some(dest) = &file.target {
        let dir = target_directory(file, dest)?;
        let target = dest.file_name().ok_or_else(changed)?;
        let expected = match plan.action {
            Action::Extract => {
                // FFmpeg created the temporary file in the destination directory.
                // Publish relative to the verified descriptor, without replacing a new arrival.
                let mut output = output.ok_or_else(changed)?;
                if output.path().parent() != dest.parent() {
                    return Err(changed());
                }
                let meta = output.as_file().metadata().map_err(failed)?;
                let temporary = output.path().file_name().ok_or_else(changed)?;
                relocate(&dir, temporary, &dir, target, &meta)?;
                output.disable_cleanup(true);
                result.track = None;
                meta
            }
            Action::Copy => staged(&dir, stage, |tmp| {
                let mut stream: fs::File = openat(
                    tmp,
                    "copy",
                    OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
                    Mode::RUSR | Mode::WUSR,
                )
                .map_err(failed)?
                .into();
                let copied = (|| {
                    if std::io::copy(&mut source, &mut stream).map_err(failed)? != file.bytes
                        || scanner::version(&source.metadata().map_err(failed)?) != file.stamp
                    {
                        return Err(changed());
                    }
                    stream.sync_all().map_err(failed)?;
                    check(file, &plan.roots, protected)?;
                    renameat_with(tmp, "copy", &dir, target, RenameFlags::NOREPLACE).map_err(failed)
                })();
                if copied.is_err() {
                    unlinkat(tmp, "copy", AtFlags::empty()).map_err(failed)?;
                }
                copied?;
                stream.metadata().map_err(failed)
            })?,
            Action::Link => {
                linkat(&parent, name, &dir, target, AtFlags::empty()).map_err(failed)?;
                before
            }
            Action::Move => {
                relocate(&parent, name, &dir, target, &before)?;
                before
            }
            _ => return Err(changed()),
        };
        let meta = regular(dest)?;
        if !matches_original(&expected, &meta) {
            return Err(changed());
        }
        result.bytes = meta.len();
        result.allocated = Some(meta.blocks().saturating_mul(512));
        result.path = dest.clone();
        result.stamp = scanner::version(&meta);
        result.links = meta.nlink();
        result.target = (plan.action == Action::Move).then(|| file.path.clone());
        result.destination_dir = result.target.as_deref().map(destination_dir).transpose()?;
    } else if plan.action == Action::Delete {
        staged(&parent, stage, |tmp| {
            relocate(&parent, name, tmp, OsStr::new("original"), &before)?;
            unlinkat(tmp, "original", AtFlags::empty()).map_err(failed)
        })?;
    } else {
        return Err(changed());
    }
    Ok(result)
}

// The scanner has already verified a durable copy outside the media tree.
pub(crate) fn retire_caption(path: &Path, before: &fs::Metadata) -> Result<()> {
    let parent = directory(path.parent().ok_or_else(changed)?)?;
    let name = path.file_name().ok_or_else(changed)?;
    if scanner::version(&regular(path)?) != scanner::version(before) {
        return Err(changed());
    }
    staged(&parent, &format!(".mymedia-sub-{}", before.ino()), |tmp| {
        relocate(&parent, name, tmp, OsStr::new("original"), before)?;
        unlinkat(tmp, "original", AtFlags::empty()).map_err(failed)
    })
}
