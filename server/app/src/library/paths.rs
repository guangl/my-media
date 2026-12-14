use crate::db::{self, Result, invalid};
use std::path::{Path, PathBuf};

pub fn check_root(raw: &str) -> Option<PathBuf> {
    let path = Path::new(raw);
    let root = db::media().canonicalize().ok()?;
    let full = path.canonicalize().ok()?;
    if !path.is_absolute() || !full.starts_with(root) || path != full || !full.is_dir() {
        return None;
    }
    let data = db::data().canonicalize().ok()?;
    if full.starts_with(&data) || data.starts_with(&full) {
        return None;
    }
    std::fs::read_dir(&full).ok()?;
    Some(full)
}

pub(super) fn validate(roots: Vec<String>) -> Result<Vec<String>> {
    if !(1..=32).contains(&roots.len()) {
        return Err(invalid("需要 1 至 32 个目录"));
    }
    let mut paths: Vec<PathBuf> = vec![];
    for raw in roots {
        let p = check_root(raw.trim()).ok_or_else(|| {
            invalid("请使用媒体根目录下可读的绝对路径，不能包含符号链接或应用数据")
        })?;
        if paths
            .iter()
            .any(|other| other.starts_with(&p) || p.starts_with(other))
        {
            return Err(invalid("目录重复或嵌套"));
        }
        paths.push(p);
    }
    Ok(paths
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect())
}

pub async fn check_paths(roots: Vec<String>) -> Result<Vec<String>> {
    tokio::task::spawn_blocking(move || {
        validate(roots).map(|paths| {
            paths
                .into_iter()
                .map(|path| {
                    let writable = std::ffi::CString::new(path.as_bytes()).is_ok_and(|p| {
                        // SAFETY: p lives through access and is NUL terminated.
                        unsafe { libc::access(p.as_ptr(), libc::W_OK) == 0 }
                    });
                    format!(
                        "{path} · 可读 · {}",
                        if writable {
                            "具备写权限"
                        } else {
                            "只读"
                        }
                    )
                })
                .collect()
        })
    })
    .await
    .map_err(db::offline)?
}
