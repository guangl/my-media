use super::super::{Action, File, Plan};
use super::{changed, failed};
use crate::{
    db::{Result, invalid},
    library, media, resources,
};
use std::{
    collections::HashSet,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

pub(super) fn regular(path: &Path) -> Result<fs::Metadata> {
    let m = path.symlink_metadata().map_err(failed)?;
    if !m.is_file() || path.canonicalize().map_err(failed)? != path {
        return Err(changed());
    }
    Ok(m)
}

// Link, move and delete change the inode's ctime. A second alias would fail
// its stamp check only after the first path had already been modified.
pub(in crate::files) fn check_alias(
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

pub(in crate::files) fn check_plan(plan: &Plan, protected: &[PathBuf]) -> Result<()> {
    let mut seen = HashSet::new();
    for file in &plan.files {
        let meta = check(file, &plan.roots, protected)?;
        check_alias(plan.action, &mut seen, &meta)?;
    }
    Ok(())
}

pub(super) fn check(file: &File, roots: &[String], protected: &[PathBuf]) -> Result<fs::Metadata> {
    if !roots
        .iter()
        .any(|r| file.path.starts_with(r) && library::check_root(r).is_some())
    {
        return Err(changed());
    }
    let meta = regular(&file.path)?;
    if media::version(&meta) != file.stamp {
        return Err(changed());
    }
    if resources::in_use(&file.path) || protected.iter().any(|p| file.path.starts_with(p)) {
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
