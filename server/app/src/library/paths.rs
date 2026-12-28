use crate::infrastructure::db::{self, Result, invalid};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

pub fn check_root(raw: &str) -> Option<PathBuf> {
    readable_root(raw).filter(|path| writable(path))
}

fn writable(path: &Path) -> bool {
    std::ffi::CString::new(path.as_os_str().as_bytes()).is_ok_and(|p| {
        // SAFETY: the path stays NUL terminated until access returns.
        unsafe { libc::access(p.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
    })
}

fn readable_root(raw: &str) -> Option<PathBuf> {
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
        let p = readable_root(&raw).ok_or_else(|| {
            invalid(&format!(
                "无法读取目录 {}，请检查挂载和读取权限，不能包含符号链接或应用数据",
                raw
            ))
        })?;
        if !writable(&p) {
            return Err(invalid(&format!(
                "目录只读或不可进入：{raw}，请确认媒体卷读写挂载和服务账号写权限"
            )));
        }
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
                .map(|path| format!("{path} · 可读 · 具备写权限"))
                .collect()
        })
    })
    .await
    .map_err(db::offline)?
}

pub async fn directories(path: Option<String>) -> Result<serde_json::Value> {
    tokio::task::spawn_blocking(move || {
        let denied = || invalid("目录不可读，请检查服务端挂载和读取权限");
        let root = db::media().canonicalize().map_err(|_| denied())?;
        let current = path.map_or_else(|| root.clone(), PathBuf::from);
        let dir = readable_root(current.to_str().ok_or_else(denied)?).ok_or_else(denied)?;
        let mut children = Vec::new();
        for entry in std::fs::read_dir(&dir).map_err(|_| denied())? {
            let entry = entry.map_err(|_| denied())?;
            if entry.file_type().map_err(|_| denied())?.is_dir()
                && let Ok(name) = entry.file_name().into_string()
            {
                children.push(name);
            }
        }
        children.sort();
        Ok(serde_json::json!({
            "path":dir, "parent":dir.parent().filter(|p| p.starts_with(&root)), "children":children
        }))
    })
    .await
    .map_err(db::offline)?
}
