use crate::db::Conn;
use crate::db::TextRow;
use crate::db::uuid;
use diesel::sql_query;
use diesel::sql_types::{Array, Text};
use diesel_async::RunQueryDsl;
use serde_json::Value;
use std::collections::HashSet;

mod ordering;

pub(crate) fn valid_page(lib: &str, ids: &[String]) -> bool {
    uuid(lib)
        && (1..=50).contains(&ids.len())
        && ids.iter().all(|item| uuid(item))
        && ids.iter().collect::<HashSet<_>>().len() == ids.len()
}

pub(crate) async fn summaries(c: &mut Conn, lib: String, ids: Vec<String>) -> Option<Value> {
    let data = sql_query(include_str!("summary.sql"))
        .bind::<Text, _>(lib)
        .bind::<Array<Text>, _>(ids)
        .get_result::<TextRow>(c)
        .await
        .ok()?;
    serde_json::from_str(&data.data).ok()
}

pub(crate) async fn order(c: &mut Conn, item: String) -> Option<Value> {
    let data = sql_query(include_str!("order.sql"))
        .bind::<Text, _>(item)
        .get_result::<TextRow>(c)
        .await
        .ok()?;
    let mut rows: Vec<Value> = serde_json::from_str(&data.data).ok()?;
    ordering::annotate(&mut rows);
    Some(Value::Array(rows))
}

#[cfg(test)]
mod tests;
