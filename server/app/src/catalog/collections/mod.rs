use crate::{
    db::TextRow,
    db::{self, Result, invalid, offline},
};
use diesel::{
    sql_query,
    sql_types::{BigInt, Bool, Text},
};
use diesel_async::RunQueryDsl;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
pub(crate) struct Request {
    revision: i64,
    #[serde(flatten)]
    action: Action,
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
enum Action {
    Create { title: String, items: Vec<String> },
    Add { id: String, items: Vec<String> },
    Rename { id: String, title: String },
    Remove { id: String, key: String },
    Order { id: String, keys: Vec<String> },
    Split { id: String },
    Reset { id: String },
    Display { collapsed: bool },
}
#[derive(Deserialize, Serialize, Default)]
#[serde(default)]
struct Edit {
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    added: BTreeSet<String>,
    excluded: BTreeSet<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    order: Vec<String>,
    hidden: bool,
}
#[derive(Deserialize)]
struct Settings {
    edits: BTreeMap<String, Edit>,
    collapsed: bool,
    next: String,
}
fn stale() -> connectrpc::ConnectError {
    invalid("合集或媒体库已变化，请刷新后再试")
}
fn name(s: String) -> Result<String> {
    let title = s.trim();
    if title.is_empty() || title.chars().count() > 120 || title.chars().any(char::is_control) {
        return Err(invalid("请填写 1 到 120 字的合集名称"));
    }
    Ok(title.to_string())
}
async fn selection(c: &mut db::Conn, lib: &str, ids: Vec<String>) -> Result<BTreeSet<String>> {
    if ids.is_empty() || ids.len() > 100 || ids.iter().any(|id| !crate::db::uuid(id)) {
        return Err(stale());
    }
    let rows=sql_query("SELECT CASE WHEN provider='tmdb' AND external_id<>'' THEN 'tmdb:'||external_id ELSE 'file:'||id::text END data
 FROM mymedia.catalog WHERE library_id=$1::uuid AND NOT removed AND id IN (SELECT jsonb_array_elements_text($2::jsonb)::uuid)")
 .bind::<Text,_>(lib).bind::<Text,_>(json!(ids).to_string()).load::<TextRow>(c).await.map_err(offline)?;
    if rows.len() != ids.len() {
        return Err(stale());
    }
    Ok(rows.into_iter().map(|r| r.data).collect())
}
pub(crate) async fn read(c: &mut db::Conn, lib: &str) -> Result<Value> {
    let mut report = load(c, lib).await?;
    for group in report["groups"].as_array_mut().ok_or_else(stale)? {
        group.as_object_mut().ok_or_else(stale)?.remove("legacy");
    }
    Ok(report)
}

async fn load(c: &mut db::Conn, lib: &str) -> Result<Value> {
    if !crate::db::uuid(lib) {
        return Err(stale());
    }
    let row = sql_query(include_str!("read.sql"))
        .bind::<Text, _>(lib)
        .get_result::<TextRow>(c)
        .await
        .map_err(|_| stale())?;
    let mut report: Value = serde_json::from_str(&row.data).map_err(offline)?;
    for group in report["groups"].as_array_mut().ok_or_else(stale)? {
        let mut queue = Vec::new();
        let mut owned = 0;
        let mut missing = 0;
        for item in group["items"].as_array().ok_or_else(stale)? {
            if let Some(v) = item["versions"].get(0) {
                owned += 1;
                if v["playable"] == true && group["hidden"] != true {
                    queue.push(v["id"].clone())
                }
            } else if item["future"] != true && item["date"] != "" {
                missing += 1
            }
        }
        group["queue"] = json!(queue);
        group["owned"] = json!(owned);
        group["missing"] = json!(missing);
    }
    Ok(report)
}
pub(crate) async fn change(c: &mut db::Conn, lib: &str, r: Request) -> Result<()> {
    if !crate::db::uuid(lib) {
        return Err(stale());
    }
    let row=sql_query("SELECT json_build_object('collapsed',coalesce(s.collapsed,true),'edits',coalesce(s.edits,'{}'),
 'next','manual:'||gen_random_uuid())::text data FROM mymedia.library l
 LEFT JOIN mymedia.collection_settings s ON l.id=s.library_id
 WHERE l.id=$1::uuid AND NOT retired AND kind='movie' AND coalesce(s.revision,0)=$2")
 .bind::<Text,_>(lib).bind::<BigInt,_>(r.revision).get_result::<TextRow>(c).await.map_err(|_|stale())?;
    let mut state: Settings = serde_json::from_str(&row.data).map_err(offline)?;
    match r.action {
        Action::Display { collapsed } => state.collapsed = collapsed,
        Action::Create { title, items } => {
            let added = selection(c, lib, items).await?;
            state.edits.insert(
                state.next,
                Edit {
                    title: Some(name(title)?),
                    added,
                    ..Default::default()
                },
            );
        }
        action => {
            let id = match &action {
                Action::Add { id, .. }
                | Action::Rename { id, .. }
                | Action::Remove { id, .. }
                | Action::Order { id, .. }
                | Action::Split { id }
                | Action::Reset { id } => id.clone(),
                _ => return Err(stale()),
            };
            let report = load(c, lib).await?;
            let current = report["groups"]
                .as_array()
                .ok_or_else(stale)?
                .iter()
                .find(|g| g["id"] == id)
                .ok_or_else(stale)?;
            let keys: BTreeSet<_> = current["items"]
                .as_array()
                .ok_or_else(stale)?
                .iter()
                .filter_map(|i| i["key"].as_str())
                .collect();
            let manual = id.starts_with("manual:");
            // Move old display-name edits on first write so reset cannot revive them.
            if let Some(old) = current["legacy"].as_str()
                && let Some(edit) = state.edits.remove(old)
            {
                state.edits.entry(id.clone()).or_insert(edit);
            }
            let edit = state.edits.entry(id.clone()).or_default();
            match action {
                Action::Add { items, .. } => {
                    for key in selection(c, lib, items).await? {
                        edit.excluded.remove(&key);
                        edit.added.insert(key);
                    }
                }
                Action::Rename { title, .. } => edit.title = Some(name(title)?),
                Action::Remove { key, .. } => {
                    if !keys.contains(key.as_str()) {
                        return Err(stale());
                    }
                    edit.added.remove(&key);
                    edit.order.retain(|s| s != &key);
                    if !manual {
                        edit.excluded.insert(key);
                    }
                }
                Action::Order { keys: order, .. } => {
                    if !order.is_empty()
                        && (order.len() != keys.len()
                            || order.iter().map(String::as_str).collect::<BTreeSet<_>>() != keys)
                    {
                        return Err(stale());
                    }
                    edit.order = order
                }
                Action::Split { .. } if !manual => edit.hidden = true,
                Action::Reset { .. } if manual => return Err(stale()),
                Action::Split { .. } | Action::Reset { .. } => {
                    state.edits.remove(&id);
                }
                _ => return Err(stale()),
            }
        }
    }
    let count=sql_query("INSERT INTO mymedia.collection_settings(library_id,revision,collapsed,edits)
 SELECT id,1,$3,$4::jsonb FROM mymedia.library WHERE id=$1::uuid AND kind='movie' AND NOT retired
 ON CONFLICT(library_id) DO UPDATE SET revision=mymedia.collection_settings.revision+1,collapsed=excluded.collapsed,edits=excluded.edits
 WHERE mymedia.collection_settings.revision=$2")
 .bind::<Text,_>(lib).bind::<BigInt,_>(r.revision).bind::<Bool,_>(state.collapsed).bind::<Text,_>(json!(state.edits).to_string())
 .execute(c).await.map_err(offline)?;
    if count != 1 {
        return Err(stale());
    }
    Ok(())
}
