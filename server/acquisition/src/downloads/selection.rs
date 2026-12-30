//! Resolve public single-feature jobs before starting their payload. File IDs
//! are downloader IDs, never offsets in the response array.
use super::{Qb, task};
use crate::{
    Result,
    delivery::{self, feature},
    network::{bytes, read},
    num, project, releases, remove, rows, s,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
use unicode_normalization::UnicodeNormalization;

pub(crate) const INVALID: &str = "文件清单不完整或无法唯一确认正片，未启动下载";
type Files = BTreeMap<u64, (String, u64)>;

pub(crate) fn bind(job: &mut Value, show: &Value) {
    if matches!(s(&show["kind"]), "anime" | "movie" | "series")
        && job["_file"].is_null()
        && job["_pack"].is_null()
    {
        job["_selectFeature"] = project(
            show,
            &["kind", "season", "title", "originalTitle", "_english"],
        );
    }
}

fn choose(job: &Value, files: &Files) -> Result<BTreeSet<u64>> {
    let show = &job["_selectFeature"];
    let mut names = BTreeSet::new();
    let mut videos = vec![];
    let mut captions = vec![];
    for (&id, (name, size)) in files {
        if name.contains(['\\', ':'])
            || name.chars().any(char::is_control)
            || name.split('/').any(|x| matches!(x, "" | "." | ".."))
            || !names.insert(name.nfc().collect::<String>().to_lowercase())
        {
            return Err(INVALID);
        }
        let path = Path::new(name);
        if feature::supplementary(Path::new(""), path, show)
            || path.iter().any(|c| c.eq_ignore_ascii_case("sample"))
        {
            continue;
        }
        let stem = delivery::stem(path);
        if stem
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word.eq_ignore_ascii_case("sample") || word == "样片")
        {
            continue;
        }
        if delivery::video(path) {
            if *size == 0 {
                return Err(INVALID);
            }
            videos.push((id, stem));
        } else if matches!(
            delivery::ext(path).as_str(),
            "ass" | "srt" | "ssa" | "sup" | "vtt"
        ) {
            captions.push((id, stem));
        }
    }
    if job["_pack"].is_object() {
        let manifest = &job["_pack"];
        let groups = crate::season_packs::groups(show, manifest)?;
        let expected = manifest["sizes"].as_object().ok_or(INVALID)?;
        if files.len() != expected.len()
            || manifest["digest"] != job["_expected"]
            || manifest["ref"] != show["ref"]
            || manifest["season"] != show["season"]
        {
            return Err(INVALID);
        }
        let mut wanted = BTreeSet::new();
        let episodes = rows(&job["_episodes"]);
        if episodes.first() != Some(&job["n"])
            || episodes.iter().any(|n| !groups.contains_key(&num(n)))
        {
            return Err(INVALID);
        }
        for (&id, (path, size)) in files {
            let (root, name) = path.split_once('/').ok_or(INVALID)?;
            if root != s(&manifest["root"])
                || expected.get(name).and_then(Value::as_u64) != Some(*size)
            {
                return Err(INVALID);
            }
            if episodes
                .iter()
                .any(|ep| groups[&num(ep)].iter().any(|f| f == name))
            {
                wanted.insert(id);
            }
        }
        return Ok(wanted);
    }
    let pack = videos.len() > 1;
    let selected = &show["episodeFile"];
    if selected.is_object() {
        if !matches!(s(&show["kind"]), "anime" | "series")
            || selected["digest"] != job["_expected"]
            || selected["season"] != show["season"]
            || selected["fileCount"] != files.len()
            || selected["episode"] != job["n"]
        {
            return Err(INVALID);
        }
        videos.retain(|(id, _)| {
            let (name, size) = &files[id];
            selected["path"] == *name && selected["size"] == *size
        });
    } else if matches!(s(&show["kind"]), "anime" | "series") {
        let target = (num(&show["season"]), num(&job["n"]));
        videos.retain(|(_, name)| match releases::episode(name) {
            Some((season, n)) => {
                season == target.0 && (n == target.1 || !pack && n == num(&job["ep"]))
            }
            None => !pack,
        });
    }
    let [(main, title)] = videos.as_slice() else {
        return Err(INVALID);
    };
    let mut wanted = BTreeSet::from([*main]);
    for (id, name) in captions {
        let related = name == *title || name.starts_with(&format!("{title}."));
        if related
            || !pack
                && matches!(
                    name.to_lowercase().as_str(),
                    "zh" | "chs"
                        | "cht"
                        | "zho"
                        | "chi"
                        | "简体"
                        | "繁体"
                        | "简中"
                        | "繁中"
                        | "中文"
                        | "eng"
                        | "en"
                        | "jpn"
                        | "ja"
                )
        {
            wanted.insert(id);
        }
    }
    Ok(wanted)
}

fn flatten(nodes: &[Value], prefix: &str, files: &mut Files) -> Result<()> {
    for node in nodes {
        let name = s(&node["name"]);
        if name.is_empty() || name.contains('/') {
            return Err(INVALID);
        }
        let path = format!("{prefix}{name}");
        let children = rows(&node["resources"]);
        if children.is_empty() {
            let id = node["file_index"].as_u64().ok_or(INVALID)?;
            let size = node["size_bytes"].as_u64().ok_or(INVALID)?;
            if files.insert(id, (path, size)).is_some() {
                return Err(INVALID);
            }
        } else {
            flatten(children, &format!("{path}/"), files)?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn xunlei(job: &Value, response: &Value) -> Result<Value> {
    resolved(job, response).map(|(indices, _)| indices)
}

pub(crate) fn resolved(job: &Value, response: &Value) -> Result<(Value, Value)> {
    if response["complete"] != true || response["url"] != job["url"] {
        return Err(INVALID);
    }
    let mut files = Files::new();
    flatten(rows(&response["resources"]), "", &mut files)?;
    let indices = choose(job, &files)?;
    let mut manifest = json!({});
    for id in &indices {
        let (path, size) = &files[id];
        manifest[path] = json!(size);
    }
    Ok((json!(indices), manifest))
}

pub(crate) fn ready(job: &Value, task: &Value) -> bool {
    job["_selectFeature"].is_object()
        && job["_xl"].is_null()
        && job["_manual"] != true
        && matches!(s(&task["state"]), "stoppedDL" | "pausedDL")
}

fn stopped(qb: &Qb, j: &Value) -> Result<Value> {
    let tasks = qb.tasks()?;
    let t = task(&tasks, j)?.ok_or(INVALID)?;
    if !matches!(s(&t["state"]), "stoppedDL" | "pausedDL") || t["progress"].as_f64() != Some(0.) {
        return Err(INVALID);
    }
    Ok(t.clone())
}

// Re-read both the binding and file table before starting. A restart between
// filePrio and start can repeat this safely, and never enables a disabled file.
pub(crate) fn prepare(qb: &Qb, j: &mut Value) -> Result<bool> {
    let mut before = None;
    for _ in 0..2 {
        let t = stopped(qb, j)?;
        let hash = s(&t["hash"]);
        let list = read(qb.get("torrents/files").query(&[("hash", hash)]))?;
        let mut files = Files::new();
        let mut active = BTreeSet::new();
        for row in list.as_array().ok_or(INVALID)? {
            let id = row["index"].as_u64().ok_or(INVALID)?;
            let size = row["size"].as_u64().ok_or(INVALID)?;
            if files
                .insert(id, (s(&row["name"]).to_owned(), size))
                .is_some()
            {
                return Err(INVALID);
            }
            match row["priority"].as_u64() {
                Some(0) => {}
                Some(1 | 6 | 7) => {
                    active.insert(id);
                }
                _ => return Err(INVALID),
            }
        }
        if files.is_empty() && before.is_none() {
            return Ok(false);
        }
        if before.as_ref().is_some_and(|prev| prev != &files) {
            return Err(INVALID);
        }
        let keep = choose(j, &files)?;
        if !keep.is_subset(&active) {
            return Err(INVALID);
        }
        let skip = active
            .difference(&keep)
            .map(u64::to_string)
            .collect::<Vec<_>>();
        if skip.is_empty() {
            stopped(qb, j)?;
            j["_wanted"] = json!(keep.iter().map(|id| &files[id]).collect::<Vec<_>>());
            remove(j, "_selectFeature");
            return Ok(true);
        }
        before = Some(files);
        bytes(qb.post("torrents/filePrio").form(&[
            ("hash", hash),
            ("id", &skip.join("|")),
            ("priority", "0"),
        ]))?;
    }
    Err(INVALID)
}
