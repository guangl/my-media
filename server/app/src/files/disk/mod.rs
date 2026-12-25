use super::{Action, File, Plan};
use crate::{
    db::{Result, invalid},
    media,
};
pub(crate) use naming::validate_template;
pub(in crate::files) use planning::{intake, plan};
use rustix::fs::{
    AtFlags, Mode, OFlags, RenameFlags, linkat, mkdirat, openat, renameat_with, statat, unlinkat,
};
use rustix::io::Errno;
use std::{
    ffi::OsStr,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
pub(in crate::files) use validation::check_plan;
use validation::{check, regular};

pub(super) mod companions;
pub(super) mod naming;
mod planning;
pub(super) mod validation;

fn failed<T>(_: T) -> connectrpc::ConnectError {
    invalid("文件不可用或权限不足，操作已中止")
}
fn changed() -> connectrpc::ConnectError {
    invalid("文件或目录已变化，请重新预览")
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
    if media::version(&source.metadata().map_err(failed)?) != file.stamp {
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
                        || media::version(&source.metadata().map_err(failed)?) != file.stamp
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
        result.stamp = media::version(&meta);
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

// The media has already verified a durable copy outside the media tree.
pub(crate) fn retire_caption(path: &Path, before: &fs::Metadata) -> Result<()> {
    let parent = directory(path.parent().ok_or_else(changed)?)?;
    let name = path.file_name().ok_or_else(changed)?;
    if media::version(&regular(path)?) != media::version(before) {
        return Err(changed());
    }
    staged(&parent, &format!(".mymedia-sub-{}", before.ino()), |tmp| {
        relocate(&parent, name, tmp, OsStr::new("original"), before)?;
        unlinkat(tmp, "original", AtFlags::empty()).map_err(failed)
    })
}
