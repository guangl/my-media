//! Keep failed releases separate from the short-lived retry queue. A fresh
//! catalogue binding must never inherit another file's failed releases.
use super::finish;
use crate::{
    Acquisition, Result,
    downloads::{self, Qb},
    entries, now, num, project, recovery, remove, s,
};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

fn name(title: &str) -> String {
    if title.starts_with("私密视频 ") {
        return String::new();
    }
    title
        .nfkc()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

pub(crate) fn excluded(
    history: &Value,
    original: &Value,
    reference: &Value,
    title: &str,
    hash: &str,
) -> bool {
    if history["original"] != *original || history["ref"] != *reference {
        return false;
    }
    let title = name(title);
    history["versions"][hash].is_string()
        || !title.is_empty() && entries(&history["versions"]).any(|(_, v)| v == &title)
}

pub(super) fn reject(st: &mut Value, k: &str, reason: &str) -> Value {
    let job = &st["_upgrades"][k];
    let Some(hash) = downloads::digest(s(&job["_expected"])) else {
        return finish(st, k, reason, false);
    };
    let title = job["title"].clone();
    let release = job["version"]["title"].clone();
    let binding = project(job, &["original", "ref"]);
    let q = &mut st["_quality"];
    let history = &mut q["rejected"][k];
    if project(history, &["original", "ref"]) != binding {
        *history = binding;
    }
    history["versions"][hash] = json!(name(s(&release)));
    let count = num(&q["switch"][k]["count"]);
    if !release.is_string() {
        return finish(st, k, reason, false);
    }
    if count >= 2 {
        return finish(st, k, &format!("{reason}，已换源两次"), false);
    }
    q["switch"][k] = json!({"count":count+1,"reason":reason,"release":release});
    q["manual"][k] = title;
    for field in ["later", "retry"] {
        remove(&mut q[field], k);
    }
    remove(&mut st["_upgrades"], k);
    json!({"retrying":true,"reason":reason})
}

// Only qB's active download states count. A stop request is durable before
// sending it, and no replacement may start until the original has stopped.
pub(super) fn stalled(
    service: &Acquisition,
    st: &mut Value,
    qb: &Qb,
    k: &str,
    t: &Value,
) -> Result<bool> {
    let j = &mut st["_upgrades"][k];
    if j["_stopping"] == true {
        if recovery::stopped(t) {
            return Ok(true);
        }
        if !recovery::stalled(t) || j["_watch"]["point"] != recovery::point(t) {
            remove(j, "_stopping");
            remove(j, "_watch");
            return Ok(false);
        }
    }
    let window = recovery::seconds("QB_STALL_SECONDS");
    if window == 0 || !recovery::stalled(t) || !qb.online() {
        remove(j, "_watch");
        return Ok(false);
    }
    if !recovery::observe(j, t, window, now()) {
        return Ok(false);
    }
    let tasks = qb.tasks()?;
    let Some(fresh) = downloads::task(&tasks, j)? else {
        return Ok(false);
    };
    if recovery::point(fresh) != recovery::point(t) || !recovery::stalled(fresh) {
        remove(j, "_watch");
        return Ok(false);
    }
    j["_stopping"] = json!(true);
    service.commit(st)?;
    qb.action("stop", fresh)?;
    Ok(downloads::task(&qb.tasks()?, &st["_upgrades"][k])?.is_some_and(recovery::stopped))
}
