//! Preserve retired subscriptions outside all active queues, including on restart.
//! Reading a snapshot never rewrites the file. The next normal atomic save persists it.
use crate::{Result, delivery, entries, model, remove, s, snapshot};
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::Path};
use uuid::Uuid;

const PENDING: &str = "_pendingMigration";

pub(super) fn legacy(row: &Value) -> bool {
    row["kind"] == "av" || s(&row["ref"]).starts_with("av:")
}

pub(super) fn count(state: &Value) -> usize {
    ["shows", "people"]
        .iter()
        .map(|k| entries(&state[PENDING][*k]).count())
        .sum()
}

fn move_rows(
    active: &mut Value,
    pending: &mut Value,
    field: &str,
    select: impl Fn(&str, &Value) -> bool,
) -> Result<()> {
    let Some(map) = active.get_mut(field).and_then(Value::as_object_mut) else {
        return Ok(());
    };
    let keys: Vec<_> = map
        .iter()
        .filter(|(k, v)| select(k, v))
        .map(|(k, _)| k.clone())
        .collect();
    for key in keys {
        let row = map.remove(&key).unwrap();
        if !pending[field].is_null() && !pending[field].is_object() {
            return Err("待迁移状态无效");
        }
        if pending[field].get(&key).is_some() {
            return Err("待迁移记录冲突，请保留原始状态文件");
        }
        pending[field][key] = row;
    }
    Ok(())
}

pub(super) fn park(state: &mut Value) -> Result<()> {
    let mut pending = state
        .as_object_mut()
        .unwrap()
        .remove(PENDING)
        .unwrap_or_else(|| json!({}));
    if !pending.is_object() {
        return Err("待迁移状态无效");
    }
    move_rows(state, &mut pending, "shows", |_, v| legacy(v))?;
    move_rows(state, &mut pending, "people", |_, v| legacy(v))?;
    let keys = entries(&pending["shows"])
        .map(|(key, _)| key.clone())
        .collect::<BTreeSet<_>>();
    for field in ["history", "status", "seen", "inventory"] {
        move_rows(state, &mut pending, field, |k, _| keys.contains(k))?;
    }
    move_rows(state, &mut pending, "jobs", |_, v| {
        legacy(v) || keys.contains(s(&v["key"]))
    })?;
    move_rows(state, &mut pending, "_upgrades", |_, v| {
        legacy(v) || v["title"] == "私密视频"
    })?;
    let tags = entries(&pending["jobs"])
        .map(|(tag, _)| tag.clone())
        .chain(entries(&pending["_upgrades"]).map(|(_, v)| s(&v["tag"]).to_owned()))
        .collect::<BTreeSet<_>>();
    if state["_quality"]["cleanup"].is_object() {
        move_rows(&mut state["_quality"], &mut pending, "cleanup", |tag, v| {
            legacy(v) || tags.contains(tag)
        })?;
    }
    if pending != json!({}) {
        state[PENDING] = pending;
    }
    Ok(())
}

// A local reference can only come from a verified delivery. It is never a
// provider ID and must not be accepted by search, import or resubscription.
pub(super) fn local(show: &Value) -> bool {
    s(&show["ref"]).starts_with("local:")
}

fn local_movie(key: &str, updated: &Value) -> Option<Value> {
    let id = Uuid::parse_str(key).ok()?.simple().to_string();
    Some(json!({
        "kind":"movie","ref":format!("local:{id}"),"title":format!("私密影片 · {}", &id[..8]),
        "enabled":false,"notify":false,"total":1,"season":1,"skip":[],"updated":updated,
        "image":"","originalTitle":"","year":0,"bgm":0,"day":0
    }))
}

pub(super) fn validate(key: &str, show: &Value) -> Result<()> {
    if local(show) && local_movie(key, &show["updated"]).as_ref() == Some(show) {
        return Ok(());
    }
    model::validate(show)
}

// Reconcile only a single completed download with the original file. Leave
// ambiguous jobs, missing media and all other retired rules untouched.
fn confirmed(pending: &Value, key: &str, show: &Value) -> Option<(String, Value)> {
    let movie = local_movie(key, &show["updated"])?;
    let status = &pending["status"][key];
    let mut jobs = entries(&pending["jobs"]).filter(|(_, j)| j["key"] == key);
    let (tag, job) = jobs.next()?;
    if ![
        tag.strip_prefix("af-")
            .and_then(|id| Uuid::parse_str(id).ok())
            .is_some(),
        show["kind"] == "av",
        show["enabled"] == false,
        model::validate(show).is_ok(),
        status["finished"] == true,
        status["available"] == true,
        job["kind"] == "av",
        job["n"] == 1,
        jobs.next().is_none(),
        pending["cleanup"].get(tag).is_none(),
        pending["seen"].get(key).is_none(),
        pending["inventory"].get(key).is_none(),
    ]
    .into_iter()
    .all(|valid| valid)
    {
        return None;
    }
    let receipt = &pending["history"][key]["1"];
    let expected = snapshot::proof(tag, job, receipt)?;
    let actual = delivery::identity(Path::new(s(&receipt["path"]))).ok()?;
    (actual == json!(expected)).then(|| (tag.clone(), movie))
}

pub(super) fn restore(state: &mut Value) -> bool {
    let pending = &state[PENDING];
    let verified: Vec<_> = entries(&pending["shows"])
        .filter_map(|(key, show)| {
            let (tag, movie) = confirmed(pending, key, show)?;
            if state["shows"].get(key).is_some() || state["jobs"].get(&tag).is_some() {
                return None;
            }
            Some((key.clone(), tag, movie))
        })
        .collect();
    if verified.is_empty() {
        return false;
    }
    let mut pending = state[PENDING].take();
    for (key, tag, movie) in verified {
        let mut job = pending["jobs"][&tag].take();
        job["_legacyShow"] = pending["shows"][&key].take();
        job["_legacyStatus"] = pending["status"][&key].take();
        job["kind"] = json!("movie");
        state["shows"][&key] = movie;
        state["status"][&key] = json!({"at":job["_legacyStatus"]["at"], "have":[1],
            "finished":true, "available":true, "gaps":[], "errors":[], "decisions":[]});
        state["history"][&key] = pending["history"][&key].take();
        state["jobs"][&tag] = job;
        for field in ["shows", "status", "history", "jobs"] {
            remove(
                &mut pending[field],
                if field == "jobs" { &tag } else { &key },
            );
            if pending[field] == json!({}) {
                remove(&mut pending, field);
            }
        }
    }
    if pending == json!({}) {
        remove(state, PENDING);
    } else {
        state[PENDING] = pending;
    }
    true
}

#[cfg(test)]
#[path = "../../tests/unit/migration/tests.rs"]
mod tests;
