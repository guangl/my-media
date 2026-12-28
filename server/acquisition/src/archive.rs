use crate::{
    Result, delivery,
    downloads::{self, Qb},
    num, s, var,
};
use mymedia_subscriptions::archive::{INVALID, disc_path, disc_title, episode, root};
#[cfg(test)]
use mymedia_subscriptions::archive::{item, link, metadata, public, same};
pub(crate) use mymedia_subscriptions::archive::{search, torrent};
use mymedia_subscriptions::network::{bytes, read};
use rustix::fs::statvfs;
use serde_json::Value;
use sha1::{Digest, Sha1};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::Path,
};
use unicode_normalization::UnicodeNormalization;
#[cfg(test)]
#[path = "../tests/unit/archive/tests.rs"]
pub(crate) mod tests;
pub fn space(j: &Value) -> Result<()> {
    let size = j["_file"]["size"]
        .as_u64()
        .filter(|n| (1..=9 << 30).contains(n))
        .ok_or(INVALID)?;
    let reserved = var("MIN_GIB")
        .parse::<u64>()
        .unwrap_or(5)
        .saturating_mul(1 << 30);
    for (kind, factor) in [("stage", 3), ("series", 1)] {
        if available(&delivery::root(kind)?)? < reserved.saturating_add(size * factor) {
            return Err("光盘提取空间不足");
        }
    }
    Ok(())
}
fn available(root: &Path) -> Result<u64> {
    let d = statvfs(root).map_err(|_| INVALID)?;
    Ok(d.f_bavail.saturating_mul(d.f_frsize))
}
fn safe(k: &str, path: &str) -> bool {
    path.starts_with(&format!("{k}/"))
        && !path.contains(['\\', ':'])
        && !path.chars().any(char::is_control)
        && path.split('/').all(|x| !matches!(x, "" | "." | ".."))
}
type Files = BTreeMap<u64, (String, u64)>;
fn table(k: &str, rows: &[Value]) -> Result<(Files, BTreeSet<u64>)> {
    let mut files = Files::new();
    let mut names = BTreeSet::new();
    let mut active = BTreeSet::new();
    for r in rows {
        let index = r["index"].as_u64().ok_or(INVALID)?;
        let name = s(&r["name"]);
        let size = r["size"].as_u64().ok_or(INVALID)?;
        let priority = r["priority"].as_u64().ok_or(INVALID)?;
        if !safe(k, name)
            || !names.insert(name.nfc().collect::<String>().to_lowercase())
            || files.insert(index, (name.to_owned(), size)).is_some()
            || !matches!(priority, 0 | 1 | 6 | 7)
            || r["progress"].as_f64() != Some(0.)
        {
            return Err(INVALID);
        }
        if priority != 0 {
            active.insert(index);
        }
    }
    Ok((files, active))
}
pub fn prepare(qb: &Qb, j: &Value, t: &Value) -> Result<bool> {
    let k = root(j)?;
    let f = &j["_file"];
    let hash = s(&t["hash"]);
    let path = s(&f["path"]);
    if !safe(k, path)
        || !(delivery::video(Path::new(path)) || disc_path(j, Path::new(path)))
        || downloads::digest(s(&f["sha1"])).is_none()
        || num(&f["size"]) < 1
    {
        return Err(INVALID);
    }
    let mut before = None;
    for _ in 0..3 {
        let tasks = qb.tasks()?;
        let task = downloads::task(&tasks, j)?.ok_or(INVALID)?;
        if !matches!(s(&task["state"]), "stoppedDL" | "pausedDL")
            || task["progress"].as_f64() != Some(0.)
            || ["completed", "downloaded", "downloaded_session", "dlspeed"]
                .iter()
                .any(|key| task.get(*key).is_some_and(|x| x.as_u64() != Some(0)))
        {
            return Err(INVALID);
        }
        let list = read(qb.get("torrents/files").query(&[("hash", hash)]))?;
        let (files, mut active) = table(k, list.as_array().ok_or(INVALID)?)?;
        if files.is_empty() {
            return Ok(false);
        }
        if before.as_ref().is_some_and(|old| old != &files) {
            return Err(INVALID);
        }
        let index = files
            .iter()
            .find(|(_, (p, n))| p == path && f["size"] == *n)
            .map(|(i, _)| *i)
            .ok_or(INVALID)?;
        before = Some(files);
        let (ids, priority) = if !active.remove(&index) {
            (index.to_string(), "1")
        } else if active.is_empty() {
            return Ok(true);
        } else {
            (
                active
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join("|"),
                "0",
            )
        };
        bytes(qb.post("torrents/filePrio").form(&[
            ("hash", hash),
            ("id", &ids),
            ("priority", priority),
        ]))?;
    }
    Ok(false)
}
pub fn verify(show: &Value, j: &Value, path: &Path, base: &Path) -> Result<()> {
    let k = root(j)?;
    let f = &j["_file"];
    if !safe(k, s(&f["path"]))
        || base.join(s(&f["path"])) != path
        || !(disc_path(j, path) && disc_title(show, &format!("{} DVD", delivery::stem(path)))
            || delivery::video(path) && episode(show, &delivery::stem(path)) == Some(num(&j["n"])))
    {
        return Err(INVALID);
    }
    let before = delivery::identity(path)?;
    if before[2] != f["size"] {
        return Err(INVALID);
    }
    verify_contents(path, f, &before)
}

fn verify_contents(path: &Path, f: &Value, before: &Value) -> Result<()> {
    let mut file = File::open(path).map_err(|_| INVALID)?;
    let mut hash = Sha1::new();
    let mut buf = vec![0_u8; 131072];
    loop {
        let n = file.read(&mut buf).map_err(|_| INVALID)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    if f["sha1"] != downloads::hex(&hash.finalize()) || *before != delivery::identity(path)? {
        return Err(INVALID);
    }
    Ok(())
}
