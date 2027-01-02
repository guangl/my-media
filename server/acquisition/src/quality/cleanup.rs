//! Reclaim only files in the manifest of a verified transfer. The downloader
//! forgets the torrent without deleting data. We unlink verified files after
//! its task disappears, including any unselected, partially allocated files.
use crate::{
    Acquisition, Result,
    commands::event,
    delivery,
    downloads::{self, Qb},
    entries, model, network, now, num, project, remove, rows, s,
};
use media_organizer_core::disk::delivery::{purge, valid_relative as valid};
use serde_json::{Value, json};
use std::{fs, io::ErrorKind, os::unix::fs::MetadataExt, path::Path};

const UNSAFE: &str = "无法确认下载暂存文件归属";
const IO: &str = "无法清理下载暂存文件";

fn transfer(job: &Value) -> Value {
    let mut receipt = project(job, &["tag", "_expected"]);
    if job["_xl"].is_object() {
        receipt["transfer"] = project(
            job,
            &[
                "tag",
                "_expected",
                "movieId",
                "kind",
                "url",
                "_selectFeature",
                "_xl",
                "hash",
            ],
        );
    }
    receipt
}

pub(super) fn abandon(st: &mut Value, k: &str) {
    let tag = s(&st["_upgrades"][k]["tag"]).to_owned();
    if st["_quality"]["cleanup"][&tag].is_null() {
        enqueue(st, k, false);
        if st["_quality"]["cleanup"][&tag].is_object() {
            st["_quality"]["cleanup"][tag]["partial"] = json!(true);
        }
    }
}

pub(super) fn enqueue(st: &mut Value, k: &str, empty: bool) {
    let job = &st["_upgrades"][k];
    let tag = s(&job["tag"]).to_owned();
    if model::matches("^upgrade-[a-f0-9]{32}$", &tag)
        && downloads::digest(s(&job["_expected"])).is_some()
    {
        let mut receipt = transfer(job);
        receipt["empty"] = json!(empty);
        st["_quality"]["cleanup"][tag] = receipt;
    }
}

// Queue only after the library copy has been published. The queue and the
// matching revision / completed jobs are committed in the same state write.
pub(crate) fn delivered(st: &mut Value, job: &Value) {
    let tag = s(&job["tag"]);
    if model::matches("^af-[a-f0-9]{32}$", tag) {
        let mut receipt = project(job, &["tag", "_expected"]);
        receipt["delivery"] = json!(true);
        st["_quality"]["cleanup"][tag] = receipt;
    }
}

pub(super) fn published(st: &mut Value, job: &Value, kind: &str, copy: Value) {
    let tag = s(&job["tag"]);
    if model::matches("^upgrade-[a-f0-9]{32}$", tag) {
        let mut r = transfer(job);
        r["movieId"] = job["movieId"].clone();
        r["kind"] = json!(kind);
        r["copy"] = copy;
        st["_quality"]["cleanup"][tag] = r;
    }
}

#[cfg(test)]
#[path = "../../tests/unit/quality/cleanup/tests.rs"]
mod tests;

fn relative<'a>(base: &Path, path: &'a Path) -> Result<&'a str> {
    path.strip_prefix(base)
        .map_err(|_| UNSAFE)?
        .to_str()
        .ok_or(UNSAFE)
}

// The last entry is the video. Earlier entries are the exact sidecars
// installed with it. Library and download files must be independent.
fn verify_copy(base: &Path, kind: &str, copy: &Value, required: &mut Value) -> Result<()> {
    let name = relative(base, Path::new(s(&copy[0])))?;
    let dst = Path::new(s(&copy[2]));
    let root = delivery::root(kind)?;
    if !valid(name) || !dst.starts_with(&root) || copy[1] == copy[3] {
        return Err(UNSAFE);
    }
    if delivery::identity(dst).as_ref() != Ok(&copy[3]) {
        // The movie organizer may have renamed the same inode after install.
        if kind != "movie"
            || !root.read_dir().map_err(|_| IO)?.flatten().any(|entry| {
                delivery::video(&entry.path())
                    && delivery::identity(&entry.path()).as_ref() == Ok(&copy[3])
            })
        {
            return Err(UNSAFE);
        }
    }
    required[name] = copy[1].clone();
    Ok(())
}

fn verify_delivery(st: &Value, job: &Value, base: &Path, required: &mut Value) -> Result<()> {
    let parent = &st["jobs"][s(&job["tag"])];
    let key = s(&parent["key"]);
    let kind = s(&st["shows"][key]["kind"]);
    if parent["tag"] != job["tag"]
        || parent["hash"] != job["_expected"]
        || parent["_expected"] != job["_expected"]
    {
        return Err(UNSAFE);
    }
    let mut expected = if parent["_pack"].is_object() {
        rows(&parent["_episodes"]).to_vec()
    } else {
        vec![parent["n"].clone()]
    };
    for part in std::iter::once(parent).chain(
        entries(&st["jobs"])
            .map(|(_, p)| p)
            .filter(|p| p["_parentTag"] == job["tag"]),
    ) {
        let index = expected
            .iter()
            .position(|n| n == &part["n"])
            .ok_or(UNSAFE)?;
        expected.swap_remove(index);
        let receipt = &st["history"][key][num(&part["n"]).to_string()];
        let copies = rows(&part["_copies"]);
        let video = copies.last().ok_or(UNSAFE)?;
        if part["state"] != "完成"
            || part["key"] != key
            || part["url"] != receipt["url"]
            || receipt["path"] != part["path"]
            || video[2] != part["path"]
            || rows(&video[3]).get(1..) != Some(rows(&receipt["identity"]))
        {
            return Err(UNSAFE);
        }
        for copy in copies {
            verify_copy(base, kind, copy, required)?;
        }
    }
    if !expected.is_empty() {
        return Err(UNSAFE);
    }
    Ok(())
}

fn verify_upgrade(st: &Value, job: &Value, base: &Path, required: &mut Value) -> Result<()> {
    let revision = rows(&st["_revisions"][s(&job["movieId"])])
        .last()
        .ok_or(UNSAFE)?;
    let copy = &job["copy"];
    let backup = Path::new(s(&copy[2])).with_file_name(format!(".quality-{}.bak", s(&job["tag"])));
    if revision["tag"] != job["tag"]
        || revision["current"] != copy[3]
        || delivery::identity(&backup)? != revision["original"]
    {
        return Err(UNSAFE);
    }
    verify_copy(base, s(&job["kind"]), copy, required)
}

fn clear_xunlei(
    service: &Acquisition,
    st: &mut Value,
    tag: &str,
    base: &Path,
    required: &mut Value,
) -> Result<bool> {
    let mut paths = vec![];
    match base.symlink_metadata() {
        Ok(meta) if meta.is_dir() => delivery::files(base, 12, true, &mut paths)?,
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        _ => return Err(UNSAFE),
    }
    let receipt = st["_quality"]["cleanup"][tag].clone();
    let mut xl = receipt["transfer"].clone();
    if receipt["requested"] == true
        && paths.is_empty()
        && (!xl.is_object() || receipt["confirmed"] == true)
    {
        return Ok(true);
    }
    if xl.is_object() {
        if xl["tag"] != tag
            || xl["_expected"] != receipt["_expected"]
            || !xl["_xl"]["id"].is_string()
        {
            return Err(UNSAFE);
        }
        let task = crate::xunlei::receipt(&mut xl)?;
        if receipt["partial"] == true && matches!(s(&task["state"]), "downloading" | "queuedDL") {
            crate::xunlei::control(&mut xl, "stop")?;
            return Ok(false);
        }
        for path in &paths {
            let name = relative(base, path)?;
            let source = name.strip_suffix(".xltd").unwrap_or(name);
            let stamp = fingerprint(path)?.ok_or(UNSAFE)?;
            let manifest = &xl["_xl"]["files"];
            // Xunlei may store a single selected file as "name/name".
            // A rejected upgrade has no published copy. Fingerprinting already
            // rejects empty files. Require a completed transfer and an exact
            // match to its sole manifest entry.
            let limit = if let Some(size) = manifest[source].as_u64() {
                size
            } else if paths.len() == 1
                && entries(manifest).count() == 1
                && let Some((dir, file)) = name.split_once('/')
                && dir == file
                && manifest[file] == stamp[2]
                && (if receipt["copy"].is_array() {
                    required[name] == stamp
                } else {
                    receipt["copy"].is_null()
                        && receipt["partial"] != true
                        && receipt["empty"] == false
                        && task["state"] == "stoppedUP"
                        && source == name
                        && entries(required).next().is_none()
                })
            {
                manifest[file].as_u64().ok_or(UNSAFE)?
            } else {
                return Err(UNSAFE);
            };
            if !valid(name) || stamp[2].as_u64().is_none_or(|n| n > limit) {
                return Err(UNSAFE);
            }
            if required[name].is_null() {
                required[name] = stamp;
            }
        }
    }
    // The engine deletes a whole task. Refuse unexpected files before sending
    // the request and use the same idempotency key on a lost response.
    if paths.len() != entries(required).count() {
        return Err(UNSAFE);
    }
    for (name, stamp) in entries(required) {
        if fingerprint(&base.join(name))?.as_ref() != Some(stamp) {
            return Err(UNSAFE);
        }
    }
    st["_quality"]["cleanup"][tag]["requested"] = json!(true);
    service.save_receipt(st, Some(tag))?;
    if xl.is_object() {
        crate::xunlei::remove_transfer(&xl, receipt["partial"] == true)?;
        st["_quality"]["cleanup"][tag]["confirmed"] = json!(true);
    } else {
        crate::xunlei::remove_completed(&st["jobs"][tag])?;
    }
    Ok(false)
}

fn fingerprint(path: &Path) -> Result<Option<Value>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Ok(m) if m.nlink() == 1 => Ok(Some(delivery::identity(path)?)),
        _ => Err(UNSAFE),
    }
}

fn capture(qb: &Qb, receipt: &Value, base: &Path) -> Result<Value> {
    let list = network::read(
        qb.get("torrents/files")
            .query(&[("hash", s(&receipt["_expected"]))]),
    )?;
    let partial = receipt["partial"] == true;
    let mut saved = json!({});
    for row in list.as_array().ok_or(UNSAFE)? {
        let name = s(&row["name"]);
        if !valid(name) || saved.get(name).is_some() {
            return Err(UNSAFE);
        }
        let size = row["size"].as_u64().ok_or(UNSAFE)?;
        match fingerprint(&base.join(name))? {
            None if partial || row["priority"] == 0 => continue,
            Some(fp)
                if fp[2] == size
                    || (partial || row["priority"] == 0) && fp[2].as_u64().unwrap() < size =>
            {
                saved[name] = fp
            }
            _ => return Err(UNSAFE),
        }
    }
    if !partial && entries(&saved).next().is_none() {
        return Err(UNSAFE);
    }
    let part = format!(".{}.parts", s(&receipt["_expected"]));
    if let Some(fp) = fingerprint(&base.join(&part))? {
        saved[part] = fp;
    }
    Ok(saved)
}

fn process(service: &Acquisition, st: &mut Value, qb: &Qb, tag: &str) -> Result<bool> {
    let job = st["_quality"]["cleanup"][tag].clone();
    let hash = s(&job["_expected"]);
    let delivered = job["delivery"] == true;
    let pattern = if delivered {
        "^af-[a-f0-9]{32}$"
    } else {
        "^upgrade-[a-f0-9]{32}$"
    };
    if job["tag"] != tag
        || !model::matches(pattern, tag)
        || downloads::digest(hash).is_none()
        || entries(&st["_upgrades"])
            .chain(entries(&st["jobs"]).filter(|(key, _)| !delivered || *key != tag))
            .any(|(_, j)| j["tag"] == tag || j["_expected"] == hash)
    {
        return Err(UNSAFE);
    }
    let xl = job["transfer"].is_object() || delivered && st["jobs"][tag]["_xl"].is_object();
    let base = delivery::root(if xl { "xunlei" } else { "stage" })?.join(tag);
    let mut required = json!({});
    if delivered {
        verify_delivery(st, &job, &base, &mut required)?;
    } else if job["copy"].is_array() {
        verify_upgrade(st, &job, &base, &mut required)?;
    } else if entries(&st["_revisions"])
        .flat_map(|(_, v)| rows(v))
        .any(|r| r["tag"] == tag)
    {
        return Err(UNSAFE);
    }
    if xl {
        return clear_xunlei(service, st, tag, &base, &mut required);
    }
    let tasks = qb.tasks()?;
    let t = downloads::task(&tasks, &job)?;
    let remote = downloads::remote(tag);
    if t.is_some_and(|owned| owned["tags"] != tag)
        || tasks.iter().any(|other| {
            other["tags"] != tag
                && (other["hash"] == hash
                    || Path::new(s(&other["save_path"])).starts_with(&remote)
                    || Path::new(s(&other["content_path"])).starts_with(&remote))
        })
    {
        return Err(UNSAFE);
    }
    if let Some(t) = t {
        let files = if job["empty"] == true {
            if !matches!(s(&t["state"]), "stoppedDL" | "pausedDL")
                || t["progress"].as_f64() != Some(0.)
            {
                return Err(UNSAFE);
            }
            json!({})
        } else {
            if !downloads::completed(t) {
                if job["partial"] != true {
                    return Err(UNSAFE);
                }
                if !matches!(
                    s(&t["state"]),
                    "stoppedDL" | "pausedDL" | "error" | "missingFiles"
                ) {
                    qb.action("stop", t)?;
                    return Ok(false);
                }
            }
            if job["partial"] == true && !base.try_exists().map_err(|_| IO)? {
                json!({})
            } else {
                capture(qb, &job, &base)?
            }
        };
        if entries(&required).any(|(name, fp)| files[name] != *fp) {
            return Err(UNSAFE);
        }
        if job["files"].is_null() {
            st["_quality"]["cleanup"][tag]["files"] = files;
            service.save_receipt(st, Some(tag))?;
        } else if job["files"] != files {
            return Err(UNSAFE);
        }
        qb.action("delete", t)?;
        return Ok(false);
    }
    if job["partial"] == true && !base.try_exists().map_err(|_| IO)? {
        return Ok(true);
    }
    if !job["files"].is_object() || entries(&required).any(|(name, fp)| job["files"][name] != *fp) {
        return Err(UNSAFE);
    }
    purge(&base, &job["files"])?;
    Ok(true)
}

// One receipt per cycle. Retry independently of the scan and its upgrade slot.
pub(crate) fn tick(service: &Acquisition, qb: &Qb, st: &mut Value) -> Result<()> {
    let Some(tag) = entries(&st["_quality"]["cleanup"])
        .find(|(tag, r)| {
            num(&r["retry"]) <= now()
                && (qb.available()
                    || r["transfer"].is_object()
                    || st["jobs"][*tag]["_xl"].is_object())
        })
        .map(|(k, _)| k.clone())
    else {
        return Ok(());
    };
    match process(service, st, qb, &tag) {
        Ok(true) => remove(&mut st["_quality"]["cleanup"], &tag),
        outcome => {
            let r = &mut st["_quality"]["cleanup"][&tag];
            let attempts = num(&r["attempts"]) + 1;
            if attempts >= 5 && (outcome.is_err() || attempts > 5) {
                remove(&mut st["_quality"]["cleanup"], &tag);
                event(
                    st,
                    "",
                    &format!("下载暂存清理未完成，请核对下载任务 {tag}"),
                    false,
                );
            } else {
                r["attempts"] = json!(attempts);
                r["retry"] = json!(now() + if outcome.is_err() { 60 } else { 5 });
            }
        }
    }
    service.save_receipt(st, Some(&tag))
}
