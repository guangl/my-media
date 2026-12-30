//! Private bridge to the NAS service. Only a public info hash leaves this process.
use crate::{
    Result, delivery,
    downloads::{digest, error_message, magnet, selection},
    id,
    model::matches,
    network, s, var,
};
use mymedia_subscriptions::season_packs::manifest::{dict, integer};
use reqwest::Method;
use serde_json::{Value, json};
use std::{io::Read, os::unix::fs::MetadataExt, time::Duration};

#[cfg(test)]
#[path = "../../tests/unit/xunlei/tests.rs"]
mod tests;

pub(crate) const ERROR: &str = "迅雷任务未确认，请核对下载器";
pub(crate) const DOWNLOAD_FAILED: &str = "迅雷下载失败，请核对任务";
pub(crate) const FAILED: &str = "迅雷拒绝任务";

// The engine only sees a canonical public magnet, never a feed URL or credentials.
pub(crate) fn upgrade_magnet(job: &Value, data: &[u8]) -> Option<String> {
    let url = s(&job["url"]);
    let hash = digest(s(&job["_expected"]))?;
    if !matches(
        r"^https://anibt\.net/api/(?:other-)?torrent/o?rel_[a-zA-Z0-9_-]{1,175}\.torrent$",
        url,
    ) && !(matches(
        r"^https://mikanani\.me/Download/[0-9]+/[a-fA-F0-9]{40}\.torrent$",
        url,
    ) && url
        .to_ascii_lowercase()
        .ends_with(&format!("/{hash}.torrent")))
    {
        return None;
    }
    let info = dict(dict(data)?.get("info")?)?;
    if let Some(private) = info.get("private")
        && integer(private)? != 0
    {
        return None;
    }
    Some(format!("magnet:?xt=urn:btih:{hash}"))
}

fn public_hash(job: &Value) -> Option<String> {
    let tag = s(&job["tag"]);
    let eligible = if job["movieId"].is_null() {
        matches!(s(&job["kind"]), "movie" | "series") && matches(r"^af-[a-f0-9]{32}$", tag)
    } else {
        !s(&job["movieId"]).is_empty()
            && matches!(s(&job["kind"]), "anime" | "movie" | "series")
            && matches(r"^upgrade-[a-f0-9]{32}$", tag)
            && job["_selectFeature"]["kind"] == job["kind"]
            && job["_pack"].is_null()
    };
    if !eligible
        || ["_file", "_swap"].iter().any(|k| !job[*k].is_null())
        || job["_disc"] == true
        || job["private"] == true
        || !matches!(s(&job["privacy"]), "" | "public")
    {
        return None;
    }
    let url = s(&job["url"]);
    let hash = digest(s(&job["_expected"])).or_else(|| magnet(url))?;
    if job["_pack"].is_object() {
        // The season manifest has already rejected private torrents.
        if job["_pack"]["digest"] != hash
            || !matches(
                r"(?i)^https://(share\.xfsub\.org/torrent/\d{4}/\d{2}/\d{2}|itorrents\.net/torrent)/[a-f0-9]{40}\.torrent$",
                url,
            )
            || !url
                .to_ascii_lowercase()
                .ends_with(&format!("/{hash}.torrent"))
        {
            return None;
        }
    } else if url != format!("magnet:?xt=urn:btih:{hash}") {
        return None;
    }
    Some(hash)
}

fn request(method: Method, path: &str, key: &str, body: Value) -> Result<Value> {
    #[cfg(test)]
    let (base, token) = ("http://xunlei-api:8080", var("XUNLEI_API_KEY"));
    #[cfg(not(test))]
    let (base, token) = mymedia_peers::integration("xunlei")?;
    if token.is_empty() {
        return Err(ERROR);
    }
    let mut req = network::client()
        .request(method, format!("{base}/v1/{path}"))
        .bearer_auth(token);
    if key.is_empty() {
        req = req.timeout(Duration::from_secs(6));
    } else {
        req = req
            .header("Idempotency-Key", key)
            .timeout(Duration::from_secs(35));
    }
    if !body.is_null() {
        req = req.json(&body);
    }
    let response = network::send(req).map_err(|_| ERROR)?;
    let ok = response.status().is_success();
    let data: Value = serde_json::from_reader(response.take(1 << 20)).map_err(|_| ERROR)?;
    if key.is_empty() {
        return ok.then_some(data).ok_or(ERROR);
    }
    match s(&data["operation"]["status"]) {
        "failed" => Err(FAILED),
        "accepted" | "confirmed" if ok => Ok(data["operation"]["result"].clone()),
        _ => Err(ERROR),
    }
}

pub(crate) fn prepare(job: &Value) -> Option<Value> {
    if var("XUNLEI_PRIMARY") != "1" {
        return None;
    }
    let hash = public_hash(job)?;
    let tag = s(&job["tag"]);
    delivery::guard("xunlei").ok()?;
    let stage = delivery::root("xunlei").ok()?;
    let device = request(Method::GET, "device", "", Value::Null).ok()?;
    if device["logged_in"] != true || device["online"] != true {
        return None;
    }
    let mut xl = json!({"digest":hash});
    if job["_selectFeature"].is_object() {
        let listing = request(
            Method::POST,
            "resources/resolve",
            "",
            json!({"url":job["url"]}),
        )
        .ok()?;
        let (indices, manifest) = selection::resolved(job, &listing).ok()?;
        xl["indices"] = indices;
        if job["movieId"].is_string() {
            xl["files"] = manifest;
        }
    }
    let roots = request(Method::GET, "directories", "", Value::Null).ok()?;
    // The engine also lists its system folders, including writable /data and /tmp.
    let mut downloads = roots["directories"]
        .as_array()?
        .iter()
        .filter(|dir| dir["display_path"] == "/downloads");
    let root = downloads.next()?;
    if downloads.next().is_some() || root["writable"] != true || s(&root["id"]).is_empty() {
        return None;
    }
    let dir = request(
        Method::POST,
        "directories",
        &format!("{tag}-dir"),
        json!({"parent_id":root["id"],"name":tag}),
    )
    .ok()?;
    let target = stage.join(tag);
    if dir["name"] != tag
        || s(&dir["id"]).is_empty()
        || !target.is_dir()
        || target.canonicalize().ok()? != target
    {
        return None;
    }
    xl["dest"] = dir["id"].clone();
    Some(xl)
}

// False means the server explicitly refused this operation. Timeouts never fall back.
pub(crate) fn create(job: &mut Value) -> Result<bool> {
    let hash = public_hash(job).ok_or(ERROR)?;
    if job["_xl"]["digest"] != hash || s(&job["_xl"]["dest"]).is_empty() {
        return Err(ERROR);
    }
    let mut payload =
        json!({"url":format!("magnet:?xt=urn:btih:{hash}"),"destination_id":job["_xl"]["dest"]});
    if job["_selectFeature"].is_object() {
        payload["file_indices"] = job["_xl"]["indices"]
            .as_array()
            .filter(|a| !a.is_empty())
            .ok_or(ERROR)?
            .clone()
            .into();
    }
    let result = request(
        Method::POST,
        "tasks",
        &format!("{}-add", s(&job["tag"])),
        payload,
    );
    if result == Err(FAILED) {
        return Ok(false);
    }
    let row = result?;
    if s(&row["id"]).is_empty() {
        return Err(ERROR);
    }
    job["_xl"]["id"] = row["id"].clone();
    Ok(true)
}

pub(crate) fn receipt(job: &mut Value) -> Result<Value> {
    if job["_xl"]["id"].is_null() && !create(job)? {
        return Err(FAILED);
    }
    let xl = &job["_xl"];
    let task_id = s(&xl["id"]);
    if !matches("^[a-zA-Z0-9_-]+$", task_id) {
        return Err(ERROR);
    }
    let task = request(Method::GET, &format!("tasks/{task_id}"), "", Value::Null)?;
    let hash = public_hash(job).ok_or(ERROR)?;
    if task["id"] != task_id
        || task["destination_id"] != xl["dest"]
        || s(&xl["dest"]).is_empty()
        || xl["digest"] != hash
        || magnet(s(&task["url"])).as_ref() != Some(&hash)
        || !job["hash"].is_null() && job["hash"] != hash
    {
        return Err(ERROR);
    }
    let state = match s(&task["status"]) {
        "running" => "downloading",
        "paused" => "pausedDL",
        "pending" => "queuedDL",
        "complete" => "stoppedUP",
        "error" => "error",
        _ => return Err(ERROR),
    };
    let progress = if task["status"] == "complete" {
        1.0
    } else {
        (task["progress"].as_f64().unwrap_or_default() / 100.).clamp(0., 0.9999)
    };
    let speed = match (state, &task["speed_bytes_per_second"]) {
        ("error", Value::Null) => json!(0),
        (_, speed) => speed.clone(),
    };
    let mut transfer = json!({"state":state,"progress":progress,"hash":hash,"dlspeed":speed,"downloaded":task["downloaded_bytes"]});
    if state == "error" {
        // params also contains local paths, device identifiers and the magnet.
        let detail =
            error_message(&[&task["params"]["error"], &task["message"]]).unwrap_or("下载失败");
        transfer["detail"] = json!(format!("迅雷 · {detail}"));
    }
    Ok(transfer)
}

// A successful delete response only acknowledges the request. The cleanup
// worker verifies disappearance on the read-only mount in the next cycle.
pub(crate) fn remove_completed(job: &Value) -> Result<()> {
    remove_transfer(job, false)
}

pub(crate) fn remove_transfer(job: &Value, partial: bool) -> Result<()> {
    let task_id = s(&job["_xl"]["id"]);
    if task_id.is_empty() {
        return Err(ERROR);
    }
    let task = receipt(&mut job.clone())?;
    if task["state"] != "stoppedUP"
        && !(partial && matches!(s(&task["state"]), "pausedDL" | "error"))
    {
        return Err(ERROR);
    }
    request(
        Method::DELETE,
        &format!("tasks/{task_id}?delete_files=true"),
        &format!("{}-cleanup", s(&job["tag"])),
        Value::Null,
    )?;
    Ok(())
}

pub(crate) fn control(job: &mut Value, action: &str) -> Result<()> {
    if job["_xl"]["id"].is_null() {
        return Err(ERROR);
    }
    receipt(job)?;
    let (method, suffix) = match action {
        "retry" => return Ok(()),
        "stop" => (Method::POST, "/pause"),
        "startTask" => (Method::POST, "/resume"),
        "deleteTask" => (Method::DELETE, ""),
        _ => return Err(ERROR),
    };
    request(
        method,
        &format!("tasks/{}{suffix}", s(&job["_xl"]["id"])),
        &id(),
        Value::Null,
    )?;
    Ok(())
}

// A switch reads the original task, never the qB task that may still have
// the same hash and tag after a downloader migration. Never create on read.
pub(crate) fn observed(job: &Value) -> Result<Value> {
    if !job["_xl"]["id"].is_string() {
        return Err(ERROR);
    }
    let mut original = job.clone();
    crate::remove(&mut original, "_swap");
    let mut t = receipt(&mut original)?;
    if matches!(s(&t["state"]), "downloading" | "pausedDL" | "error") {
        let device = request(Method::GET, "device", "", Value::Null)?;
        if device["logged_in"] != true || device["online"] != true {
            return Err(ERROR);
        }
        // Percentages are coarse and downloaded_bytes is sometimes null.
        // Check both writes and allocation, including preallocated .xltd files.
        let base = delivery::root("xunlei")?.join(s(&job["tag"]));
        if base.canonicalize().map_err(|_| ERROR)? != base {
            return Err(ERROR);
        }
        let mut files = Vec::new();
        delivery::files(&base, 12, true, &mut files)?;
        let mut blocks = 0u64;
        let mut latest = (0, 0);
        for path in files {
            let stat = path.symlink_metadata().map_err(|_| ERROR)?;
            blocks = blocks.saturating_add(stat.blocks());
            latest = latest.max((stat.mtime(), stat.mtime_nsec()));
        }
        t["completed"] = json!([blocks, latest]);
    }
    Ok(t)
}
