use crate::infrastructure::db::ValueRow;
use crate::{
    infrastructure::db::TextRow,
    infrastructure::db::{self, Result, invalid, offline},
};
use diesel::{
    sql_query,
    sql_types::{BigInt, Bool, Integer, Nullable, Text},
};
use diesel_async::{AsyncConnection, RunQueryDsl};
use serde::{Deserialize, Serialize};
use serde_json::Value;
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
#[derive(Clone, Default, PartialEq)]
struct Edit {
    title: Option<String>,
    added: BTreeSet<String>,
    excluded: BTreeSet<String>,
    order: Vec<String>,
    hidden: bool,
}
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
    if ids.is_empty()
        || ids.len() > 100
        || ids.iter().any(|id| !crate::infrastructure::db::uuid(id))
    {
        return Err(stale());
    }
    let rows=sql_query(crate::infrastructure::db::projection::render("SELECT @{part} data
 FROM mymedia.catalog_item WHERE library_id=$1::uuid AND NOT removed AND id=ANY($2::text[]::uuid[])"))
 .bind::<Text,_>(lib).bind::<diesel::sql_types::Array<Text>,_>(&ids).load::<TextRow>(c).await.map_err(offline)?;
    if rows.len() != ids.len() {
        return Err(stale());
    }
    Ok(rows.into_iter().map(|r| r.data).collect())
}
#[derive(Serialize)]
struct Report {
    revision: i64,
    collapsed: bool,
    groups: Vec<Group>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Group {
    id: String,
    library_id: String,
    #[serde(skip)]
    legacy: Option<String>,
    title: Option<String>,
    summary: String,
    poster: String,
    backdrop: String,
    custom: bool,
    hidden: bool,
    items: Vec<Film>,
    queue: Vec<String>,
    owned: usize,
    missing: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Film {
    key: String,
    #[serde(skip)]
    position: Option<i32>,
    title: String,
    original_title: String,
    date: String,
    poster: String,
    future: bool,
    versions: Vec<Version>,
}

#[derive(Serialize)]
struct Version {
    id: String,
    path: String,
    playable: bool,
}

// A library, group or film can exist without a matching row on the right.
#[derive(Deserialize)]
struct CollectionRow {
    revision: i64,
    collapsed: bool,
    library_id: String,
    group_id: Option<String>,
    edit_id: Option<String>,
    display_title: Option<String>,
    summary: Option<String>,
    group_poster: Option<String>,
    backdrop: Option<String>,
    custom: Option<bool>,
    hidden: Option<bool>,
    part: Option<String>,
    position: Option<i32>,
    title: Option<String>,
    original_title: String,
    released: Option<String>,
    poster: Option<String>,
    future: Option<bool>,
    file_id: Option<String>,
    path: Option<String>,
    playable: Option<bool>,
}

pub(crate) async fn read(c: &mut db::Conn, lib: &str) -> Result<Value> {
    serde_json::to_value(load(c, lib).await?).map_err(offline)
}

async fn load(c: &mut db::Conn, lib: &str) -> Result<Report> {
    if !db::uuid(lib) {
        return Err(stale());
    }
    let rows = sql_query(crate::infrastructure::db::projection::render(include_str!(
        "read.sql"
    )))
    .bind::<Text, _>(lib)
    .load::<ValueRow>(c)
    .await
    .map_err(offline)?;
    let mut report = None;
    for row in rows {
        let row: CollectionRow = serde_json::from_value(row.data).map_err(offline)?;
        let report = report.get_or_insert_with(|| Report {
            revision: row.revision,
            collapsed: row.collapsed,
            groups: Vec::new(),
        });
        let Some(id) = row.group_id else { continue };
        if report.groups.last().is_none_or(|group| group.id != id) {
            report.groups.push(Group {
                id,
                library_id: row.library_id,
                legacy: row.edit_id,
                title: row.display_title,
                summary: row.summary.unwrap_or_default(),
                poster: row.group_poster.unwrap_or_default(),
                backdrop: row.backdrop.unwrap_or_default(),
                custom: row.custom.unwrap_or_default(),
                hidden: row.hidden.unwrap_or_default(),
                items: Vec::new(),
                queue: Vec::new(),
                owned: 0,
                missing: 0,
            });
        }
        let Some(key) = row.part else { continue };
        let group = report.groups.last_mut().ok_or_else(stale)?;
        // Keep repeated provider entries distinct, even if their file IDs match.
        if group
            .items
            .last()
            .is_none_or(|item| item.key != key || item.position != row.position)
        {
            let date = row.released.unwrap_or_default();
            let future = row.future.unwrap_or_default();
            if let Some(id) = &row.file_id {
                group.owned += 1;
                if row.playable == Some(true) && !group.hidden {
                    group.queue.push(id.clone());
                }
            } else if !future && !date.is_empty() {
                group.missing += 1;
            }
            group.items.push(Film {
                key,
                position: row.position,
                title: row.title.unwrap_or_default(),
                original_title: row.original_title,
                date,
                poster: row.poster.unwrap_or_default(),
                future,
                versions: Vec::new(),
            });
        }
        if let Some(id) = row.file_id {
            let item = group.items.last_mut().ok_or_else(stale)?;
            item.versions.push(Version {
                id,
                path: row.path.ok_or_else(stale)?,
                playable: row.playable.ok_or_else(stale)?,
            });
        }
    }
    report.ok_or_else(stale)
}

pub(crate) async fn change(c: &mut db::Conn, lib: &str, r: Request) -> Result<()> {
    if !crate::infrastructure::db::uuid(lib) {
        return Err(stale());
    }
    let rows = sql_query(
        "SELECT coalesce(s.collapsed,true) AS collapsed,
        'manual:'||gen_random_uuid() AS next, e.group_id,e.title,e.hidden,m.operation,m.part
        FROM mymedia.library l
        LEFT JOIN mymedia.collection_settings s ON l.id=s.library_id
        LEFT JOIN mymedia.collection_edit e ON e.library_id=l.id
        LEFT JOIN mymedia.collection_member m ON m.library_id=l.id AND m.group_id=e.group_id
        WHERE l.id=$1::uuid AND NOT retired AND kind='movie' AND coalesce(s.revision,0)=$2
        ORDER BY e.group_id,m.operation,m.position",
    )
    .bind::<Text, _>(lib)
    .bind::<BigInt, _>(r.revision)
    .load::<ValueRow>(c)
    .await
    .map_err(offline)?;
    let first = &rows.first().ok_or_else(stale)?.data;
    let mut state = Settings {
        collapsed: first["collapsed"] == true,
        next: first["next"].as_str().ok_or_else(stale)?.to_owned(),
        edits: BTreeMap::new(),
    };
    for row in rows {
        let v = row.data;
        let Some(id) = v["group_id"].as_str() else {
            continue;
        };
        let edit = state.edits.entry(id.to_owned()).or_insert_with(|| Edit {
            title: v["title"].as_str().map(str::to_owned),
            hidden: v["hidden"] == true,
            ..Default::default()
        });
        let Some(part) = v["part"].as_str() else {
            continue;
        };
        match v["operation"].as_str() {
            Some("added") => {
                edit.added.insert(part.to_owned());
            }
            Some("excluded") => {
                edit.excluded.insert(part.to_owned());
            }
            Some("order") => edit.order.push(part.to_owned()),
            _ => return Err(stale()),
        }
    }
    let before = state.edits.clone();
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
            let current = report
                .groups
                .iter()
                .find(|group| group.id == id)
                .ok_or_else(stale)?;
            let keys: BTreeSet<_> = current.items.iter().map(|item| item.key.as_str()).collect();
            let manual = id.starts_with("manual:");
            // Move old display-name edits on first write so reset cannot revive them.
            if let Some(old) = current.legacy.as_deref()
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
    c.transaction::<_,diesel::result::Error,_>(async |c| {
        let updated = sql_query("INSERT INTO mymedia.collection_settings(library_id,revision,collapsed)
            SELECT id,1,$3 FROM mymedia.library WHERE id=$1::uuid AND kind='movie' AND NOT retired
            ON CONFLICT(library_id) DO UPDATE SET revision=mymedia.collection_settings.revision+1,collapsed=excluded.collapsed
            WHERE mymedia.collection_settings.revision=$2")
            .bind::<Text,_>(lib).bind::<BigInt,_>(r.revision).bind::<Bool,_>(state.collapsed)
            .execute(c).await?;
        if updated!=1 {return Err(diesel::result::Error::NotFound)}
        for (key,old) in &before {
            if state.edits.get(key)!=Some(old){
                sql_query("DELETE FROM mymedia.collection_edit WHERE library_id=$1::uuid AND group_id=$2")
                    .bind::<Text,_>(lib).bind::<Text,_>(key).execute(c).await?;
            }
        }
        for (key,edit) in &state.edits {
            if before.get(key)==Some(edit){continue}
            sql_query("INSERT INTO mymedia.collection_edit(library_id,group_id,title,hidden,custom)
                      VALUES ($1::uuid,$2,$3,$4,$5)")
                .bind::<Text,_>(lib).bind::<Text,_>(key).bind::<Nullable<Text>,_>(&edit.title)
                .bind::<Bool,_>(edit.hidden).bind::<Bool,_>(!edit.order.is_empty()).execute(c).await?;
            let members = edit.added.iter().enumerate().map(|(i,p)|("added",i,p))
                .chain(edit.excluded.iter().enumerate().map(|(i,p)|("excluded",i,p)))
                .chain(edit.order.iter().enumerate().map(|(i,p)|("order",i,p))).collect::<Vec<_>>();
            for batch in members.chunks(500) {
                let sql=db::values("INSERT INTO mymedia.collection_member(library_id,group_id,operation,position,part)
                    VALUES ($1::uuid, $2::text, $3::text, $4::integer, $5::text)",0,&["uuid","text","text","integer","text"],batch.len());
                let mut insert=sql_query(sql).into_boxed::<diesel::pg::Pg>();
                for &(op,i,part) in batch{
                    insert=insert.bind::<Text,_>(lib).bind::<Text,_>(key).bind::<Text,_>(op)
                        .bind::<Integer,_>((i+1) as i32).bind::<Text,_>(part);
                }
                insert.execute(c).await?;
            }
        }
        Ok(())
    }).await.map_err(|err|match err {diesel::result::Error::NotFound=>stale(), e=>offline(e)})
}
