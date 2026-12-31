//! Bind a file published before a crash to its exact download and destination.
//! Missing xattrs, moved files or a modified companion remain conflicts.
use crate::{Result, num, rows, s};
use media_organizer_core::disk::delivery::{CONFLICT, identity, mark, metadata_identity};
use rustix::fs::getxattr;
use serde_json::{Value, json};
use std::{
    fs::File,
    path::{Path, PathBuf},
};

const KEY: &str = "user.mymedia-delivery-v1";

fn stamp(job: &Value, src: &Value, to: &Value) -> Option<String> {
    let tag = s(&job["tag"]);
    if tag.is_empty() || tag.len() > 96 || s(&job["key"]).is_empty() || s(&job["url"]).is_empty() {
        return None;
    }
    Some(format!(
        "{tag}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}",
        s(&job["key"]),
        num(&job["n"]),
        src[0],
        src[1],
        src[2],
        src[3],
        to[0],
        to[1],
        to[2],
        to[3]
    ))
}

pub(super) fn bind(file: &File, job: &Value, source: &Value) -> Result<()> {
    let target = metadata_identity(&file.metadata().map_err(|_| CONFLICT)?);
    if let Some(value) = stamp(job, source, &target) {
        mark(file, KEY, &value)
    }
    Ok(())
}

pub(super) fn confirm(job: &Value, src: &Value, path: &Path) -> Result<Value> {
    verify_target(job, src, path, identity(path)?)
}

// Check the same inode on both sides of the extended-attribute read.
pub(super) fn verify_target(job: &Value, src: &Value, path: &Path, target: Value) -> Result<Value> {
    let expected = stamp(job, src, &target).ok_or(CONFLICT)?;
    let mut data = [0; 384];
    let n = getxattr(path, KEY, &mut data[..]).map_err(|_| CONFLICT)?;
    if data[..n] != *expected.as_bytes() || identity(path)? != target {
        return Err(CONFLICT);
    }
    Ok(target)
}

pub(super) fn receipt(
    job: &Value,
    source: &Path,
    dest: &Path,
    root: &Path,
    subtitles: &[(&Path, PathBuf)],
) -> Result<Value> {
    let mut copies = vec![];
    for (sub, to) in subtitles {
        let id = identity(sub)?;
        let published = confirm(job, &id, to)?;
        copies.push(json!([sub, id, to, published]));
    }
    let original = identity(source)?;
    let current = confirm(job, &original, dest)?;
    copies.push(json!([source, original, dest, current]));
    let relative = dest.strip_prefix(root).map_err(|_| CONFLICT)?;
    Ok(
        json!({"_copies":copies,"_organized":relative,"score":job["score"],"url":job["url"],
        "path":dest,"device":current[0],"identity":&rows(&current)[1..],"backup":"","previous":{}}),
    )
}
