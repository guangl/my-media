use diesel::{
    pg::Pg,
    query_builder::{BoxedSqlQuery, SqlQuery},
    sql_query,
    sql_types::{Array, Nullable, Text},
};
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};

fn bind_slots(bound: usize, types: &[&str]) -> String {
    let slots = types
        .iter()
        .enumerate()
        .map(|(i, ty)| format!("${}::{ty}", bound + i + 1))
        .collect::<Vec<_>>();
    format!("({})", slots.join(", "))
}

// Each SQL file is a complete one-row query. For a batch, repeat only
// the numbered bind slots. User data never enters the statement text.
pub(crate) fn values(sql: &str, bound: usize, types: &[&str], count: usize) -> String {
    let row = |i| bind_slots(bound + i * types.len(), types);
    let first = format!("VALUES {}", row(0));
    assert!(sql.contains(&first), "missing VALUES clause for batch");
    let rows = if count == 0 {
        let columns = types
            .iter()
            .map(|ty| format!("NULL::{ty}"))
            .collect::<Vec<_>>();
        format!("SELECT {} WHERE false", columns.join(", "))
    } else {
        format!(
            "VALUES {}",
            (0..count).map(row).collect::<Vec<_>>().join(", ")
        )
    };
    sql.replacen(&first, &rows, 1)
}

// Each value has its own bind slot. PostgreSQL converts scalar text parameters
// using the explicit types in VALUES. Only real scalar array columns bind arrays.
pub(crate) fn batch(
    sql: &str,
    args: &[Value],
    types: &[&str],
    rows: &[Value],
) -> diesel::QueryResult<BoxedSqlQuery<'static, Pg, SqlQuery>> {
    if rows
        .iter()
        .any(|r| r.as_array().is_none_or(|v| v.len() != types.len()))
    {
        return Err(diesel::result::Error::SerializationError(
            "invalid SQL batch width".into(),
        ));
    }
    let statement = if types.is_empty() {
        sql.to_owned()
    } else {
        values(sql, args.len(), types, rows.len())
    };
    let mut query = sql_query(statement).into_boxed::<Pg>();
    let invalid = || diesel::result::Error::SerializationError("expected a flat SQL row".into());
    for (index, row) in std::iter::once(args)
        .chain(
            rows.iter()
                .map(|r| r.as_array().map(Vec::as_slice).unwrap_or_default()),
        )
        .enumerate()
    {
        for (column, v) in row.iter().enumerate() {
            query = match v {
                Value::Array(items) => {
                    let strings = items
                        .iter()
                        .map(|item| match item {
                            Value::String(s) => Ok(s.clone()),
                            Value::Number(n) => Ok(n.to_string()),
                            _ => Err(invalid()),
                        })
                        .collect::<diesel::QueryResult<Vec<_>>>()?;
                    query.bind::<Array<Text>, _>(strings)
                }
                Value::Null => query.bind::<Nullable<Text>, _>(None::<String>),
                Value::String(s) => query.bind::<Text, _>(s.clone()),
                Value::Number(n) if n.is_f64() && n.as_f64().is_some_and(|v| v.fract() == 0.0) => {
                    // Numeric scale distinguishes a legacy float from an integer.
                    let number = n.as_f64().unwrap();
                    let text = if index != 0 && types[column] == "numeric" {
                        format!("{number:.1}")
                    } else {
                        number.to_string()
                    };
                    query.bind::<Text, _>(text)
                }
                Value::Bool(_) | Value::Number(_) => query.bind::<Text, _>(v.to_string()),
                Value::Object(_) => return Err(invalid()),
            };
        }
    }
    Ok(query)
}

// The caller names the target columns once. Only the scalar bind slots repeat.
pub(crate) async fn insert(
    c: &mut super::Conn,
    sql: &str,
    types: &[&str],
    rows: &[Value],
) -> diesel::QueryResult<()> {
    let sql = format!("{sql} VALUES {}", bind_slots(0, types));
    execute_batches(c, &sql, types, rows).await
}

// Bound the number of parameters and the memory held by a single statement.
// The caller owns the transaction across all chunks and dependent writes.
pub(crate) async fn execute_batches(
    c: &mut super::Conn,
    sql: &str,
    types: &[&str],
    rows: &[Value],
) -> diesel::QueryResult<()> {
    for part in rows.chunks(500) {
        batch(sql, &[], types, part)?.execute(c).await?;
    }
    Ok(())
}

pub(crate) fn document(rows: &mut Vec<Value>, key: &[Value], value: &Value) {
    append(rows, key, &mut 0, &mut vec![], value);
}

pub(crate) fn properties(rows: &mut Vec<Value>, key: &[Value], value: &Value) {
    let mut ordinal = 0;
    if let Some(obj) = value.as_object() {
        for (name, child) in obj {
            append(rows, key, &mut ordinal, &mut vec![name.clone()], child);
        }
    } else {
        append(rows, key, &mut ordinal, &mut vec![], value);
    }
}

fn append(
    rows: &mut Vec<Value>,
    key: &[Value],
    ordinal: &mut usize,
    path: &mut Vec<String>,
    v: &Value,
) {
    let mut entry = json!({"path":path});
    entry["kind"] = match v {
        Value::Object(_) => "object",
        Value::Array(_) => "array",
        Value::Null => "null",
        Value::Bool(_) => {
            entry["boolean_value"] = v.clone();
            "boolean"
        }
        Value::Number(_) => {
            entry["number_value"] = v.clone();
            "number"
        }
        Value::String(_) => {
            entry["string_value"] = v.clone();
            "string"
        }
    }
    .into();
    *ordinal += 1;
    let mut row = key.to_vec();
    row.extend([
        json!(*ordinal),
        json!(path),
        entry["kind"].take(),
        entry["string_value"].take(),
        entry["number_value"].take(),
        entry["boolean_value"].take(),
    ]);
    rows.push(Value::Array(row));
    let mut visit = |part, value: &Value| {
        path.push(part);
        append(rows, key, ordinal, path, value);
        path.pop();
    };
    match v {
        Value::Object(map) => {
            for (k, item) in map {
                visit(k.clone(), item)
            }
        }
        Value::Array(list) => {
            for (i, item) in list.iter().enumerate() {
                visit(i.to_string(), item)
            }
        }
        _ => {}
    }
}
