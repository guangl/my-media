use super::super::{Action, File, Item};
use super::{
    changed,
    companions::{Sidecars, related},
    destination_dir, failed,
    naming::{component, destination, season_directory},
    validation::regular,
};
use crate::{
    db::{Result, invalid},
    library, media,
};
use std::{
    collections::HashSet,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

pub(in crate::files) fn intake(mut items: Vec<Item>, root: usize) -> Result<Vec<File>> {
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

pub(in crate::files) fn plan(items: Vec<Item>, action: Action, root: usize) -> Result<Vec<File>> {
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
            || !media::same(item.path.to_str().ok_or_else(changed)?, &item.fingerprint)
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
                stamp: media::version(&m),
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
