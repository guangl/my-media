//! Compute a delta against the last published revision. Rows for siblings
//! that did not change are never deleted or rewritten.
use super::layout::{ROOT, child, identity, shape};
use super::models::model;
use crate::infrastructure::db::{self, Conn};
use diesel::QueryResult;
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Delta {
    removed: Vec<Value>,
    added: Vec<Value>,
    clear: BTreeMap<&'static str, Vec<Value>>,
    details: BTreeMap<&'static str, Vec<Value>>,
    properties: Vec<Value>,
}

impl Delta {
    pub fn between(before: Option<&Value>, after: &Value) -> Self {
        let mut delta = Self::default();
        delta.visit(
            ROOT,
            "control",
            json!([null, "root", null, null]),
            before,
            after,
        );
        delta
    }

    fn visit(
        &mut self,
        id: &str,
        kind: &'static str,
        link: Value,
        mut old: Option<&Value>,
        v: &Value,
    ) {
        if old == Some(v) {
            return;
        }
        if old.is_some_and(|prev| shape(prev) != shape(v) || !v.is_object() && !v.is_array()) {
            self.removed.push(json!([id]));
            old = None;
        }
        if old.is_none() {
            self.added.push(json!([
                id,
                link[0],
                link[1],
                link[2],
                link[3],
                kind,
                shape(v),
                v.as_str(),
                v.as_number(),
                v.as_bool()
            ]));
        }
        if let Some(list) = v.as_array() {
            let item = kind.strip_prefix("list:").unwrap_or("item");
            let prior = old.and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
            for (i, val) in list.iter().enumerate() {
                if prior.get(i) != Some(val) {
                    let pos = i + 1;
                    self.visit(
                        &identity(id, "member", &pos.to_string()),
                        item,
                        json!([id, "member", null, pos]),
                        prior.get(i),
                        val,
                    );
                }
            }
            for pos in list.len() + 1..=prior.len() {
                self.removed
                    .push(json!([identity(id, "member", &pos.to_string())]));
            }
            return;
        }
        let Some(object) = v.as_object() else { return };
        let member = kind.strip_prefix("map:");
        for (key, val) in object {
            let Some(target) = member.or_else(|| child(kind, key)) else {
                continue;
            };
            let previous = old.and_then(|p| p.get(key));
            if previous == Some(val) {
                continue;
            }
            let relation = if member.is_some() { "member" } else { key };
            let entry = member.map(|_| key.as_str());
            self.visit(
                &identity(id, relation, entry.unwrap_or("")),
                target,
                json!([id, relation, entry, null]),
                previous,
                val,
            );
        }
        if let Some(previous) = old.and_then(Value::as_object) {
            for key in previous.keys().filter(|k| !object.contains_key(*k)) {
                if member.is_some() {
                    self.removed.push(json!([identity(id, "member", key)]));
                } else if child(kind, key).is_some() {
                    self.removed.push(json!([identity(id, key, "")]));
                }
            }
        }
        if member.is_some() {
            return;
        }
        let local = |v: &Value| -> Value {
            Value::Object(
                v.as_object()
                    .unwrap()
                    .iter()
                    .filter(|(k, _)| child(kind, k).is_none())
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            )
        };
        let mut fields = local(v);
        if let Some(previous) = old {
            if local(previous) == fields {
                return;
            }
            self.clear.entry("property").or_default().push(json!([id]));
            if model(kind).is_some() {
                self.clear.entry(kind).or_default().push(json!([id]));
            }
        }
        if let Some(schema) = model(kind) {
            let mut row = vec![json!(id)];
            for &(key, _, ty) in schema.columns {
                let value = &fields[key];
                let matches = match ty {
                    "text" => value.is_string(),
                    "bigint" => value.is_i64(),
                    "boolean" => value.is_boolean(),
                    "numeric" => value.is_number(),
                    _ => unreachable!(),
                };
                row.push(if matches {
                    fields.as_object_mut().unwrap().remove(key).unwrap()
                } else {
                    Value::Null
                });
            }
            self.details
                .entry(kind)
                .or_default()
                .push(Value::Array(row));
        }
        db::properties(&mut self.properties, &[json!(id)], &fields);
    }

    pub async fn apply(self, c: &mut Conn) -> QueryResult<()> {
        for chunk in self.removed.chunks(500) {
            db::batch(
                "DELETE FROM mymedia.acquisition_record WHERE id IN (VALUES ($1::uuid))",
                &[],
                &["uuid"],
                chunk,
            )?
            .execute(c)
            .await?;
        }
        for (table, ids) in self.clear {
            db::execute_batches(
                c,
                &format!(
                    "DELETE FROM mymedia.acquisition_{table} WHERE record_id IN (VALUES ($1::uuid))"
                ),
                &["uuid"],
                &ids,
            )
            .await?;
        }
        db::insert(c,"INSERT INTO mymedia.acquisition_record(id,parent_id,relation,entry_key,position,model,shape,string_value,number_value,boolean_value)",
            &["uuid","uuid","text","text","integer","text","text","text","numeric","boolean"],&self.added).await?;
        for (table, rows) in self.details {
            let schema = model(table).unwrap();
            let mut columns = vec!["record_id"];
            let mut types = vec!["uuid"];
            for &(_, column, ty) in schema.columns {
                columns.push(column);
                types.push(ty);
            }
            db::insert(
                c,
                &format!(
                    "INSERT INTO mymedia.acquisition_{table}({})",
                    columns.join(",")
                ),
                &types,
                &rows,
            )
            .await?;
        }
        db::insert(c,"INSERT INTO mymedia.acquisition_property(record_id,ordinal,path,kind,string_value,number_value,boolean_value)",
            &["uuid","integer","text[]","text","text","numeric","boolean"],&self.properties).await
    }
}
