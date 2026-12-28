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
use rustix::fs::{AtFlags, CWD, Mode, OFlags, openat, unlinkat};
use serde_json::{Value, json};
use std::{fs, io::ErrorKind, os::unix::fs::MetadataExt, path::Path};

const UNSAFE: &str = "无法确认下载暂存文件归属";
const IO: &str = "无法清理下载暂存文件";

pub(super) fn enqueue(st: &mut Value, k: &str, empty: bool) {
    let job = &st["_upgrades"][k];
    let tag = s(&job["tag"]).to_owned();
    if model::matches("^upgrade-[a-f0-9]{32}$", &tag)
        && downloads::digest(s(&job["_expected"])).is_some()
    {
        let mut receipt = project(job, &["tag", "_expected"]);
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
        let mut r = project(job, &["tag", "_expected", "movieId"]);
        r["kind"] = json!(kind);
        r["copy"] = copy;
        st["_quality"]["cleanup"][tag] = r;
    }
}

// The last entry is the video. Earlier entries are the exact sidecars
// installed with it. Library and download files must be independent.
fn verify_copy(base: &Path, kind: &str, copy: &Value, required: &mut Value) -> Result<()> {
    let source = Path::new(s(&copy[0]))
        .strip_prefix(base)
        .map_err(|_| UNSAFE)?;
    let name = source.to_str().ok_or(UNSAFE)?;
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
    required: &Value,
) -> Result<bool> {
    let mut paths = vec![];
    if base.try_exists().map_err(|_| IO)? {
        delivery::files(base, 12, true, &mut paths)?;
    }
    if st["_quality"]["cleanup"][tag]["requested"] == true && paths.is_empty() {
        return Ok(true);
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
    service.commit(st)?;
    crate::xunlei::remove_completed(&st["jobs"][tag])?;
    Ok(false)
}

fn fingerprint(path: &Path) -> Result<Option<Value>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Ok(m) if m.nlink() == 1 => Ok(Some(delivery::identity(path)?)),
        _ => Err(UNSAFE),
    }
}

fn valid(name: &str) -> bool {
    !name.contains('\\') && name.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

fn capture(qb: &Qb, receipt: &Value, base: &Path) -> Result<Value> {
    let list = network::read(
        qb.get("torrents/files")
            .query(&[("hash", s(&receipt["_expected"]))]),
    )?;
    let mut saved = json!({});
    for row in list.as_array().ok_or(UNSAFE)? {
        let name = s(&row["name"]);
        if !valid(name) || saved.get(name).is_some() {
            return Err(UNSAFE);
        }
        let size = row["size"].as_u64().ok_or(UNSAFE)?;
        match fingerprint(&base.join(name))? {
            None if row["priority"] == 0 => continue,
            Some(fp) if fp[2] == size || row["priority"] == 0 && fp[2].as_u64().unwrap() < size => {
                saved[name] = fp
            }
            _ => return Err(UNSAFE),
        }
    }
    if entries(&saved).next().is_none() {
        return Err(UNSAFE);
    }
    let part = format!(".{}.parts", s(&receipt["_expected"]));
    if let Some(fp) = fingerprint(&base.join(&part))? {
        saved[part] = fp;
    }
    Ok(saved)
}

fn purge(base: &Path, files: &Value) -> Result<()> {
    // Pin each parent without following symlinks. Never recurse through a
    // directory or delete a file that was added after recording the manifest.
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    for (name, expected) in entries(files) {
        if !valid(name) {
            return Err(UNSAFE);
        }
        let path = base.join(name);
        if !path.try_exists().map_err(|_| IO)? {
            continue;
        }
        let mut dir = openat(CWD, base, flags, Mode::empty()).map_err(|_| IO)?;
        let mut parents = vec![];
        let mut parts = name.split('/');
        let leaf = parts.next_back().unwrap();
        for part in parts {
            let next = openat(&dir, part, flags, Mode::empty()).map_err(|_| IO)?;
            parents.push((dir, part));
            dir = next;
        }
        let file = fs::File::from(
            openat(
                &dir,
                leaf,
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|_| IO)?,
        );
        let m = file.metadata().map_err(|_| IO)?;
        if !m.is_file() || m.nlink() != 1 || delivery::metadata_identity(&m) != *expected {
            return Err(UNSAFE);
        }
        unlinkat(&dir, leaf, AtFlags::empty()).map_err(|_| IO)?;
        for (parent, name) in parents.into_iter().rev() {
            let _ = unlinkat(&parent, name, AtFlags::REMOVEDIR);
        }
    }
    let _ = fs::remove_dir(base);
    Ok(())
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
    let xl = delivered && st["jobs"][tag]["_xl"].is_object();
    let base = delivery::root(if xl { "xunlei" } else { "stage" })?.join(tag);
    let mut required = json!({});
    if delivered {
        verify_delivery(st, &job, &base, &mut required)?;
        if xl {
            return clear_xunlei(service, st, tag, &base, &required);
        }
    } else if job["copy"].is_array() {
        verify_upgrade(st, &job, &base, &mut required)?;
    } else if entries(&st["_revisions"])
        .flat_map(|(_, v)| rows(v))
        .any(|r| r["tag"] == tag)
    {
        return Err(UNSAFE);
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
                return Err(UNSAFE);
            }
            capture(qb, &job, &base)?
        };
        if entries(&required).any(|(name, fp)| files[name] != *fp) {
            return Err(UNSAFE);
        }
        if job["files"].is_null() {
            st["_quality"]["cleanup"][tag]["files"] = files;
            service.commit(st)?;
        } else if job["files"] != files {
            return Err(UNSAFE);
        }
        qb.action("delete", t)?;
        return Ok(false);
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
            num(&r["retry"]) <= now() && (qb.available() || st["jobs"][*tag]["_xl"].is_object())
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
    service.commit(st)
}
