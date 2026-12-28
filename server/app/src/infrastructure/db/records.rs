use chrono::{DateTime, NaiveDate, SecondsFormat, TimeDelta};
use diesel::deserialize::{QueryableByName, Result};
use diesel::pg::Pg;
use diesel::row::{Field, NamedRow, Row};
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};
use std::io::Read;
use std::str::from_utf8;

pub(crate) struct ValueRow {
    pub(crate) data: Value,
}

impl ValueRow {
    pub(crate) fn media_info(&mut self) -> Value {
        let fields = self.data.as_object_mut().unwrap();
        let probe = fields.remove("probe");
        let supplement = fields.remove("supplement");
        let tracks = fields.remove("tracks");
        let Some(Value::Object(mut info)) = supplement else {
            return Value::Null;
        };
        if let Some(Value::Object(core)) = probe {
            info.extend(core);
        }
        if let Some(Value::Array(items)) = tracks {
            info.insert("tracks".into(), Value::Array(items));
        }
        Value::Object(info)
    }

    pub(crate) fn content(mut self) -> Value {
        let obj = self.data.as_object_mut().unwrap();
        obj.remove("position");
        obj.remove("item_id");
        obj.remove("total");
        self.data
    }

    pub(crate) async fn all(c: &mut super::Conn, sql: &str) -> diesel::QueryResult<Value> {
        diesel::sql_query(sql).load::<Self>(c).await.map(Self::list)
    }

    // A LEFT JOIN preserves the parent even when it has no children.
    pub(crate) fn with_children(
        rows: Vec<Self>,
        parent: &[&str],
        key: &str,
        list: &str,
    ) -> diesel::QueryResult<Value> {
        let first = rows.first().ok_or(diesel::result::Error::NotFound)?;
        let mut result = json!({});
        for &name in parent {
            result[name] = first.data[name].clone();
        }
        result[list] = rows
            .into_iter()
            .filter(|row| !row.data[key].is_null())
            .map(|mut row| {
                if let Some(fields) = row.data.as_object_mut() {
                    for &name in parent {
                        fields.remove(name);
                    }
                }
                row.data
            })
            .collect();
        Ok(result)
    }

    pub(crate) fn list(rows: Vec<Self>) -> Value {
        Value::Array(rows.into_iter().map(|row| row.data).collect())
    }
}

pub(crate) struct TupleRow {
    pub(crate) data: Value,
}

impl QueryableByName<Pg> for ValueRow {
    fn build<'a>(row: &impl NamedRow<'a, Pg>) -> Result<Self> {
        Ok(Self {
            data: project(row, false)?,
        })
    }
}

impl QueryableByName<Pg> for TupleRow {
    fn build<'a>(row: &impl NamedRow<'a, Pg>) -> Result<Self> {
        Ok(Self {
            data: project(row, true)?,
        })
    }
}

fn project<'a>(row: &impl NamedRow<'a, Pg>, tuple: bool) -> Result<Value> {
    let count = row.field_count();
    let mut result = if tuple { json!([]) } else { json!({}) };
    for i in 0..count {
        let field = Row::get(row, i).ok_or("missing result column")?;
        let name = field.field_name().ok_or("unnamed result column")?;
        let key = name;
        let value = match field.value() {
            Some(raw) => decode(raw.get_oid().get(), raw.as_bytes())?,
            None => Value::Null,
        };
        if let Value::Array(values) = &mut result {
            values.push(value);
        } else if result.get(key).is_some() {
            return Err(format!("duplicate result key {key}").into());
        } else {
            result[key] = value;
        }
    }
    Ok(result)
}

// Native arrays encode dimensions, element identifiers and lengths as big-endian words.
fn word(bytes: &mut &[u8]) -> Result<i32> {
    let mut buf = [0; 4];
    bytes.read_exact(&mut buf)?;
    Ok(i32::from_be_bytes(buf))
}

fn element(input: &mut &[u8], oid: u32) -> Result<Value> {
    let len = word(input)?;
    if len == -1 {
        return Ok(Value::Null);
    }
    let raw = input
        .split_off(..usize::try_from(len)?)
        .ok_or("truncated PostgreSQL value")?;
    decode(oid, raw)
}

fn array(mut input: &[u8]) -> Result<Vec<Value>> {
    let dimensions = word(&mut input)?;
    let _flags = word(&mut input)?;
    let oid = word(&mut input)? as u32;
    if dimensions == 0 {
        return Ok(Vec::new());
    }
    if dimensions != 1 {
        return Err("expected a one-dimensional array".into());
    }
    let count = usize::try_from(word(&mut input)?)?;
    let _lower = word(&mut input)?;
    if count > input.len() / 4 {
        return Err("invalid array size".into());
    }
    let values = (0..count)
        .map(|_| element(&mut input, oid))
        .collect::<Result<Vec<_>>>()?;
    if !input.is_empty() {
        return Err("trailing array bytes".into());
    }
    Ok(values)
}

pub(crate) fn restore(result: &mut Value, fields: Value) -> Result<()> {
    if let Value::Array(fields) = fields {
        for mut f in fields {
            let mut slot = &mut *result;
            for step in f["path"].as_array().ok_or("missing extension path")? {
                let key = step.as_str().ok_or("invalid path")?;
                if slot.is_null() {
                    *slot = json!({});
                }
                if let Value::Array(list) = slot {
                    let index = key.parse::<usize>()?;
                    if index == list.len() {
                        list.push(Value::Null)
                    }
                    slot = list.get_mut(index).ok_or("invalid array position")?;
                } else {
                    slot = slot
                        .as_object_mut()
                        .ok_or("invalid object path")?
                        .entry(key)
                        .or_insert(Value::Null)
                }
            }
            *slot = match f["kind"].as_str() {
                Some("object") if slot.is_object() => continue,
                Some("array") if slot.is_array() => continue,
                Some("object") => json!({}),
                Some("array") => json!([]),
                Some("null") => Value::Null,
                Some("string") => f["string_value"].take(),
                Some("number") => f["number_value"].take(),
                Some("boolean") => f["boolean_value"].take(),
                _ => return Err("unknown extension type".into()),
            };
        }
    }
    Ok(())
}

pub(super) fn decode(oid: u32, input: &[u8]) -> Result<Value> {
    Ok(match oid {
        16 => Value::Bool(input == [1]),
        20 => i64::from_be_bytes(input.try_into()?).into(),
        21 => i16::from_be_bytes(input.try_into()?).into(),
        23 => i32::from_be_bytes(input.try_into()?).into(),
        700 => f32::from_be_bytes(input.try_into()?).into(),
        701 => f64::from_be_bytes(input.try_into()?).into(),
        1700 => numeric(input)?,
        2950 => {
            let n = u128::from_be_bytes(input.try_into()?);
            let h = format!("{n:032x}");
            format!(
                "{}-{}-{}-{}-{}",
                &h[..8],
                &h[8..12],
                &h[12..16],
                &h[16..20],
                &h[20..]
            )
            .into()
        }
        1082 => {
            let days = i32::from_be_bytes(input.try_into()?);
            NaiveDate::from_ymd_opt(2000, 1, 1)
                .unwrap()
                .checked_add_signed(TimeDelta::days(i64::from(days)))
                .ok_or("invalid date")?
                .to_string()
                .into()
        }
        1114 | 1184 => {
            let micros = i64::from_be_bytes(input.try_into()?);
            let time = DateTime::from_timestamp_micros(
                micros
                    .checked_add(946684800000000)
                    .ok_or("invalid timestamp")?,
            )
            .ok_or("invalid timestamp")?;
            if oid == 1184 {
                time.to_rfc3339_opts(SecondsFormat::AutoSi, false).into()
            } else {
                format!("{:?}", time.naive_utc()).into()
            }
        }
        1000 | 1005 | 1007 | 1009 | 1014 | 1015 | 1016 | 1021 | 1022 | 1231 | 2951 => {
            Value::Array(array(input)?)
        }

        2249 | 2287 => return Err("expected a scalar SQL column".into()),
        _ => from_utf8(input)?.into(),
    })
}

// NUMERIC stores base-10,000 digits. Avoid rounding byte counts through f64.
fn numeric(input: &[u8]) -> Result<Value> {
    let (words, remainder) = input.as_chunks::<2>();
    if !remainder.is_empty() {
        return Err("truncated numeric".into());
    }
    let mut words = words.iter().copied().map(i16::from_be_bytes);
    let count = words.next().ok_or("missing numeric digits")?;
    let weight = words.next().ok_or("missing weight")?;
    let sign = words.next().ok_or("missing sign")?;
    let scale = usize::try_from(words.next().ok_or("missing scale")?)?;
    if words.len() != count as usize || !matches!(sign, 0 | 16384) {
        return Err("invalid numeric".into());
    }
    let digits: Vec<_> = words.collect();
    let mut text = String::new();
    for i in (-i32::try_from(scale.div_ceil(4))?..=i32::from(weight).max(0)).rev() {
        let digit = digits
            .get((i32::from(weight) - i) as usize)
            .copied()
            .unwrap_or(0);
        if i == -1 {
            text.push('.')
        }
        text.push_str(&format!("{digit:04}"));
    }
    if let Some(point) = text.find('.') {
        text.truncate(point + scale + 1)
    }
    let mut s = text.trim_start_matches('0').to_string();
    if s.is_empty() || s.starts_with('.') {
        s.insert(0, '0')
    }
    if sign != 0 {
        s.insert(0, '-')
    }
    Ok(serde_json::from_str(&s)?)
}
