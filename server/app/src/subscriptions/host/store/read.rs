//! Rehydrate typed rows inside one snapshot before any worker is admitted.
use super::layout::{ROOT, child, identity};
use super::models::{MODELS, model};
use crate::infrastructure::db::{self, Conn, ValueRow};
use diesel::{QueryResult, result::Error::RollbackTransaction as Invalid, sql_query};
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};
use std::collections::HashMap;

struct Record {
    model: String,
    data: Value,
    loaded: bool,
    children: Vec<Link>,
}
struct Link {
    id: String,
    relation: String,
    key: Option<String>,
    position: Option<u64>,
}

fn join(
    records: &mut HashMap<String, Record>,
    id: &str,
    expected: &str,
    depth: usize,
) -> QueryResult<Value> {
    let mut r = records.remove(id).ok_or(Invalid)?;
    if depth > 128 || r.model != expected || !r.loaded {
        return Err(Invalid);
    }
    for link in r.children {
        let key = link.key.as_deref();
        let index = link.position.map(|pos| pos.to_string());
        if identity(id, &link.relation, key.or(index.as_deref()).unwrap_or("")) != link.id {
            return Err(Invalid);
        }
        if let Some(list) = r.data.as_array_mut() {
            if link.position != Some(list.len() as u64 + 1) || key.is_some() {
                return Err(Invalid);
            }
            list.push(join(
                records,
                &link.id,
                expected.strip_prefix("list:").unwrap_or("item"),
                depth + 1,
            )?);
        } else {
            let (name, kind) = if let Some(item) = expected.strip_prefix("map:") {
                (key.ok_or(Invalid)?, item)
            } else {
                (
                    link.relation.as_str(),
                    child(expected, &link.relation).ok_or(Invalid)?,
                )
            };
            let value = join(records, &link.id, kind, depth + 1)?;
            if r.data
                .as_object_mut()
                .ok_or(Invalid)?
                .insert(name.to_owned(), value)
                .is_some()
            {
                return Err(Invalid);
            }
        }
    }
    Ok(r.data)
}

pub(super) async fn load(c: &mut Conn) -> QueryResult<Value> {
    let rows=sql_query("SELECT id,parent_id,relation,entry_key,position,model,shape,string_value,number_value,boolean_value
        FROM mymedia.acquisition_record ORDER BY parent_id,position").load::<ValueRow>(c).await?;
    let mut records = HashMap::with_capacity(rows.len());
    let mut links = Vec::new();
    for row in rows {
        let mut v = row.data;
        let id = v["id"].as_str().ok_or(Invalid)?.to_owned();
        let kind = v["model"].as_str().ok_or(Invalid)?.to_owned();
        let data = match v["shape"].as_str() {
            Some("object") => json!({}),
            Some("array") => json!([]),
            Some("null") => Value::Null,
            Some("number") => v["number_value"].take(),
            Some("boolean") => v["boolean_value"].take(),
            Some("string") => v["string_value"].take(),
            _ => return Err(Invalid),
        };
        let loaded = !data.is_object() || model(&kind).is_none();
        records.insert(
            id.clone(),
            Record {
                model: kind,
                data,
                loaded,
                children: vec![],
            },
        );
        if let Some(parent) = v["parent_id"].as_str() {
            links.push((
                parent.to_owned(),
                Link {
                    id,
                    relation: v["relation"].as_str().ok_or(Invalid)?.to_owned(),
                    key: v["entry_key"].as_str().map(str::to_owned),
                    position: v["position"].as_u64(),
                },
            ));
        } else if id != ROOT {
            return Err(Invalid);
        }
    }
    for (parent, link) in links {
        records.get_mut(&parent).ok_or(Invalid)?.children.push(link);
    }
    for schema in MODELS {
        let columns = schema
            .columns
            .iter()
            .map(|&(_, column, _)| column)
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT record_id,{columns} FROM mymedia.acquisition_{}",
            schema.name
        );
        for row in sql_query(sql).load::<ValueRow>(c).await? {
            let mut fields = row.data;
            let r = records
                .get_mut(fields["record_id"].as_str().ok_or(Invalid)?)
                .ok_or(Invalid)?;
            if r.loaded || r.model != schema.name {
                return Err(Invalid);
            }
            for &(key, column, _) in schema.columns {
                if !fields[column].is_null() {
                    r.data[key] = fields[column].take();
                }
            }
            r.loaded = true;
        }
    }
    let rows=sql_query("SELECT record_id,path,kind,string_value,number_value,boolean_value FROM mymedia.acquisition_property ORDER BY record_id,ordinal")
        .load::<ValueRow>(c).await?;
    let mut rows = rows.into_iter().map(|r| r.data).peekable();
    while let Some(first) = rows.next() {
        let id = first["record_id"].as_str().ok_or(Invalid)?.to_owned();
        let r = records.get_mut(&id).ok_or(Invalid)?;
        let mut extra = vec![first];
        while let Some(next) = rows.next_if(|f| f["record_id"] == id) {
            extra.push(next);
        }
        let mut fields = json!({});
        db::restore(&mut fields, Value::Array(extra)).map_err(|_| Invalid)?;
        for (key, value) in fields.as_object_mut().ok_or(Invalid)? {
            if r.data
                .as_object_mut()
                .ok_or(Invalid)?
                .insert(key.clone(), value.take())
                .is_some()
            {
                return Err(Invalid);
            }
        }
    }
    let result = join(&mut records, ROOT, "control", 0)?;
    if !records.is_empty() {
        return Err(Invalid);
    }
    Ok(result)
}
