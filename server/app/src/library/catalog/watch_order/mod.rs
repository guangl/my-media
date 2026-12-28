use super::inventory::{self, rollup::View};
use crate::infrastructure::db::Conn;
use crate::infrastructure::db::ValueRow;
use crate::infrastructure::db::uuid;
use diesel::sql_query;
use diesel::sql_types::{Array, Text};
use diesel_async::RunQueryDsl;
use metadata_core::ordering;
use serde_json::Value;
use std::collections::HashSet;

pub(crate) fn valid_page(lib: &str, ids: &[String]) -> bool {
    uuid(lib)
        && (1..=50).contains(&ids.len())
        && ids.iter().all(|item| uuid(item))
        && ids.iter().collect::<HashSet<_>>().len() == ids.len()
}

pub(crate) async fn summaries(c: &mut Conn, lib: String, ids: Vec<String>) -> Option<Value> {
    let data = sql_query(crate::infrastructure::db::projection::render(include_str!(
        "summary.sql"
    )))
    .bind::<Text, _>(&lib)
    .bind::<Array<Text>, _>(ids)
    .load::<ValueRow>(c)
    .await
    .ok()?;
    let totals = inventory::snapshot(c, &lib, View::Summary).await.ok()?;
    let mut summary = serde_json::Map::new();
    for mut row in data {
        let fields = row.data.as_object_mut()?;
        let id = fields.remove("id")?;
        let series = fields.remove("series")?;
        let year = fields.remove("year")?;
        let counts = &totals[series.as_str()?][year.as_str()?];
        fields.insert(
            "missing".into(),
            counts["missing"].as_u64().unwrap_or(0).into(),
        );
        fields.insert("upcoming".into(), counts["upcoming"].clone());
        fields.retain(|_, v| !v.is_null());
        summary.insert(id.as_str()?.to_owned(), row.data);
    }
    Some(Value::Object(summary))
}

pub(crate) async fn order(c: &mut Conn, item: String) -> Option<Value> {
    let data = sql_query(crate::infrastructure::db::projection::render(include_str!(
        "order.sql"
    )))
    .bind::<Text, _>(item)
    .load::<ValueRow>(c)
    .await
    .ok()?;
    let mut rows: Vec<Value> = data.into_iter().map(|r| r.data).collect();
    ordering::annotate(&mut rows);
    Some(Value::Array(rows))
}

#[cfg(test)]
#[path = "../../../../../tests/app/library/catalog/watch_order/tests.rs"]
mod tests;
