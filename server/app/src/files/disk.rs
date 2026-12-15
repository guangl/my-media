use super::{Action, File, Item, Plan};
use crate::{
    db::{Result, invalid},
    library, playback, scanner,
};
use std::{
    collections::HashSet,
    fs,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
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
fn destination(item: &Item, dir: &Path) -> Result<PathBuf> {
    let title = component(&item.title)?;
    let mut parent = dir.join(title);
    if !item.season.is_empty() {
        parent.push(component(&format!("Season {}", item.season))?)
    }
    let mut stem = item.naming.clone();
    for (key, value) in [
        ("{title}", title),
        ("{year}", &item.year),
        ("{season}", &item.season),
        ("{episode}", &item.episode),
        ("{quality}", &item.quality),
    ] {
        stem = stem.replace(key, value);
    }
    if !item.episode.is_empty() && !item.naming.contains("{episode}") {
        stem.push_str(&format!(".S{}E{}", item.season, item.episode));
    }
    let original = item
        .path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(changed)?;
    if let Some((group, _)) = original.strip_prefix('[').and_then(|s| s.split_once(']')) {
        stem = format!("[{group}] {stem}")
    }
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
        ) && !stem.to_lowercase().contains(&lower)
        {
            stem.push('.');
            stem.push_str(tag);
        }
    }
    Ok(parent.join(component(stem.trim())?))
}

fn related(item: &Item) -> Result<Vec<PathBuf>> {
    let path = &item.path;
    let dir = path.parent().ok_or_else(changed)?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(changed)?;
    let mut files = vec![];
    let mut dirs = vec![dir.to_owned()];
    let mut shared = false;
    let mut longer = HashSet::new();
    while let Some(folder) = dirs.pop() {
        for entry in fs::read_dir(&folder).map_err(failed)? {
            let e = entry.map_err(failed)?;
            let p = e.path();
            let kind = e.file_type().map_err(failed)?;
            if kind.is_dir() && folder == dir && scanner::captions::folder(&p) {
                dirs.push(p);
                continue;
            }
            if !kind.is_file() || p == *path {
                continue;
            }
            if folder == dir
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
            );
            let subtitle = suffix.starts_with('.')
                && scanner::captions::supported(&p)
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
            if companion || subtitle {
                files.push(p)
            }
        }
    }
    if shared {
        files.clear();
    }
    // Never delete or relocate a sidecar owned by a more specific video.
    files.retain(|file| !scanner::captions::belongs_to_sibling(file, &longer));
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

pub(super) fn plan(items: Vec<Item>, action: Action, root: usize) -> Result<Vec<File>> {
    let mut out = vec![];
    let mut used = HashSet::new();
    let mut names = HashSet::new();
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
            Some(destination(&item, &dir)?)
        };
        let stem = item.path.file_stem().ok_or_else(changed)?.len();
        for path in related(&item)? {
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
                item: if path == item.path {
                    Some(item.id.clone())
                } else {
                    None
                },
                path,
                destination_dir: target.as_deref().map(destination_dir).transpose()?,
                target,
                bytes: m.len(),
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

pub(super) fn apply(plan: &Plan, file: &File, protected: &[PathBuf]) -> Result<File> {
    check(file, &plan.roots, protected)?;
    let mut result = file.clone();
    if let Some(dest) = &file.target {
        let dir = dest.parent().ok_or_else(changed)?;
        fs::create_dir_all(dir).map_err(failed)?;
        if dir.canonicalize().map_err(failed)? != dir {
            return Err(changed());
        }
        match plan.action {
            Action::Copy => {
                let mut source = fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NOFOLLOW)
                    .open(&file.path)
                    .map_err(failed)?;
                if scanner::version(&source.metadata().map_err(failed)?) != file.stamp {
                    return Err(changed());
                }
                let mut output = tempfile::NamedTempFile::new_in(dir).map_err(failed)?;
                if std::io::copy(&mut source, &mut output).map_err(failed)? != file.bytes
                    || scanner::version(&source.metadata().map_err(failed)?) != file.stamp
                {
                    return Err(changed());
                }
                output.as_file().sync_all().map_err(failed)?;
                check(file, &plan.roots, protected)?;
                output.persist_noclobber(dest).map_err(failed)?;
            }
            Action::Link | Action::Move => {
                let before = regular(&file.path)?;
                if scanner::version(&before) != file.stamp {
                    return Err(changed());
                }
                fs::hard_link(&file.path, dest).map_err(failed)?;
                let after = regular(dest)?;
                if (before.dev(), before.ino()) != (after.dev(), after.ino()) {
                    return Err(changed());
                }
                if plan.action == Action::Move {
                    if scanner::version(&regular(&file.path)?) != scanner::version(&after) {
                        return Err(changed());
                    }
                    fs::remove_file(&file.path).map_err(failed)?;
                }
            }
            _ => return Err(changed()),
        }
        let meta = regular(dest)?;
        result.path = dest.clone();
        result.stamp = scanner::version(&meta);
        result.links = meta.nlink();
        result.target = (plan.action == Action::Move).then(|| file.path.clone());
        result.destination_dir = result.target.as_deref().map(destination_dir).transpose()?;
    } else if plan.action == Action::Delete {
        fs::remove_file(&file.path).map_err(failed)?;
    } else {
        return Err(changed());
    }
    Ok(result)
}
