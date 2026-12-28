use crate::{Result, downloads, entries, num, releases, s, var};
pub(crate) use backup::replacement;
use manifest::INVALID;
use mymedia_subscriptions::network::read;
#[cfg(test)]
use mymedia_subscriptions::season_packs::aliases;
pub(crate) use mymedia_subscriptions::season_packs::enabled;
#[cfg(test)]
use mymedia_subscriptions::season_packs::links;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
mod backup;
mod manifest;
#[cfg(test)]
#[path = "../../tests/unit/season_packs/manifest/tests.rs"]
mod manifest_tests;
#[cfg(test)]
#[path = "../../tests/unit/season_packs/tests.rs"]
pub(crate) mod tests;
pub fn check_submission(row: &Value, hash: &str) -> Result<()> {
    if !row["_pack"].is_object() {
        return Ok(());
    }
    if row["_pack"]["digest"] != hash {
        return Err(INVALID);
    }
    for k in ["series", "stage"] {
        check_space(
            &crate::delivery::root(k)?,
            row["size"].as_u64().ok_or(INVALID)?,
        )?;
    }
    Ok(())
}

fn check_space(root: &Path, size: u64) -> Result<()> {
    let d = rustix::fs::statvfs(root).map_err(|_| "无法核对整季下载空间")?;
    let reserve = var("MIN_GIB")
        .parse::<u64>()
        .unwrap_or(5)
        .saturating_mul(1 << 30);
    if d.f_bavail.saturating_mul(d.f_frsize) < reserve.saturating_add(size.saturating_mul(2)) {
        return Err("整季下载及入库空间不足");
    }
    Ok(())
}

// A full manifest always describes the entire season, even when a replacement
// transfer only requests a subset. Match sidecars to exactly one video.
pub(crate) fn groups(show: &Value, pack: &Value) -> Result<BTreeMap<i64, Vec<String>>> {
    let mut target = show.clone();
    target["title"] = pack["alias"].clone();
    target["originalTitle"] = Value::Null;
    let sizes = pack["sizes"].as_object().ok_or(INVALID)?;
    let mut groups = BTreeMap::new();
    let mut stems = Vec::new();
    for (name, size) in sizes {
        if !manifest::safe(name) || num(size) <= 0 {
            return Err(INVALID);
        }
        let path = Path::new(name);
        if crate::delivery::video(path) {
            let stem = crate::delivery::stem(path);
            let ep = releases::number(&target, &stem).ok_or(INVALID)?;
            if groups.insert(ep, vec![name.clone()]).is_some() {
                return Err(INVALID);
            }
            stems.push((ep, format!("{stem}.")));
        }
    }
    if !groups.keys().copied().eq(1..=num(&show["total"])) {
        return Err(INVALID);
    }
    for name in sizes
        .keys()
        .filter(|name| !crate::delivery::video(Path::new(name)))
    {
        let owners: Vec<_> = stems
            .iter()
            .filter(|(_, prefix)| name.starts_with(prefix))
            .collect();
        let [(ep, _)] = owners.as_slice() else {
            return Err(INVALID);
        };
        if !matches!(
            crate::delivery::ext(Path::new(name)).as_str(),
            "srt" | "ass" | "ssa" | "vtt"
        ) {
            return Err(INVALID);
        }
        groups.get_mut(ep).ok_or(INVALID)?.push(name.clone());
    }
    Ok(groups)
}

pub(crate) fn ready(show: &Value, j: &Value, qb: &downloads::Qb) -> Result<BTreeSet<i64>> {
    manifest::verify(show, j)?;
    let pack = &j["_pack"];
    let groups = groups(show, pack)?;
    let xl = j["_xl"].is_object();
    let root = crate::delivery::root(if xl { "xunlei" } else { "stage" })?;
    let base = root.join(s(&j["tag"]));
    if !base.is_dir() {
        return Ok(BTreeSet::new());
    }
    let mut done = BTreeSet::new();
    if !xl {
        let list = read(qb.get("torrents/files").query(&[("hash", s(&j["hash"]))]))?;
        let mut seen = BTreeSet::new();
        for f in list.as_array().ok_or(INVALID)? {
            let (dir, name) = s(&f["name"]).split_once('/').ok_or(INVALID)?;
            if dir != s(&pack["root"])
                || !seen.insert(name)
                || f["size"].as_u64().is_none()
                || f["size"] != pack["sizes"][name]
            {
                return Err(INVALID);
            }
            if f["progress"].as_f64() == Some(1.) && num(&f["priority"]) > 0 {
                done.insert(name.to_owned());
            }
        }
        if seen.len() != entries(&pack["sizes"]).count() {
            return Err(INVALID);
        }
    }
    let dir = base.join(s(&pack["root"]));
    Ok(groups
        .into_iter()
        .filter(|(_, names)| {
            names.iter().all(|name| {
                let path = dir.join(name);
                // Xunlei preallocates .xltd files; only a stable final name is eligible.
                let Ok(meta) = path.symlink_metadata() else {
                    return false;
                };
                meta.is_file()
                    && Some(meta.len()) == pack["sizes"][name].as_u64()
                    && if xl {
                        !dir.join(format!("{name}.xltd"))
                            .try_exists()
                            .unwrap_or(true)
                            && meta
                                .modified()
                                .ok()
                                .and_then(|t| t.elapsed().ok())
                                .is_some_and(|age| age.as_secs() >= 5)
                    } else {
                        done.contains(name)
                    }
            })
        })
        .map(|(ep, _)| ep)
        .collect())
}

pub fn select(show: &Value, j: &Value, base: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    manifest::verify(show, j)?;
    let pack = &j["_pack"];
    let dir = base.join(s(&pack["root"]));
    let sizes = pack["sizes"].as_object().ok_or(INVALID)?;
    let groups = groups(show, pack)?;
    let selected = groups.get(&num(&j["n"])).ok_or(INVALID)?;
    let partial = j["_partial"] == true;
    let subset = j["_wanted"].is_array();
    if !partial && !subset && paths.len() != sizes.len() {
        return Err(INVALID);
    }
    for p in paths.iter() {
        let name = p.file_name().and_then(|x| x.to_str()).ok_or(INVALID)?;
        if p.parent() != Some(&dir) {
            return Err(INVALID);
        }
        if partial && !selected.iter().any(|v| v == name) {
            continue;
        }
        if sizes.get(name).and_then(Value::as_u64)
            != Some(p.symlink_metadata().map_err(|_| INVALID)?.len())
        {
            return Err(INVALID);
        }
    }
    paths.retain(|p| selected.iter().any(|name| *p == dir.join(name)));
    if paths.len() != selected.len() {
        return Err(INVALID);
    }
    Ok(())
}

pub(crate) fn search(show: &Value) -> Result<Option<Value>> {
    mymedia_subscriptions::season_packs::search(crate::gateways::sources(), show)
}
