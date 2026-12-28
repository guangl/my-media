//! Preserve retired subscriptions outside all active queues, including on restart.
//! Reading a snapshot never rewrites the file. The next normal atomic save persists it.
use crate::{Result, entries, s};
use serde_json::{Value, json};
use std::collections::BTreeSet;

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

#[cfg(test)]
#[path = "../../tests/unit/migration/tests.rs"]
mod tests;
