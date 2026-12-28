//! Assemble the provider response at the API boundary. Each source owns its
//! fields and episodes, including repeated episodes and empty lists.
use crate::infrastructure::db::{self, Conn, ValueRow};
use diesel::{
    QueryResult, sql_query,
    sql_types::{Array, Text},
};
use diesel_async::RunQueryDsl;
use metadata_providers::harvest::RATING_FIELDS;
use serde_json::{Value, json};
use std::collections::HashMap;

const FIELDS: &[&str] = &[
    "title",
    "original_title",
    "original_languages",
    "cover_url",
    "backdrop_url",
    "imdb_id",
    "tmdb_id",
    "bangumi_id",
    "tvmaze_id",
    "dvd_id",
    "content_id",
    "title_original",
    "title_en",
    "description",
    "description_original",
    "overview",
    "synopsis",
    "release_date",
    "end_date",
    "year",
    "episode_count",
    "runtime_minutes",
    "actors",
    "actresses",
    "voice_actors",
    "other_cast",
    "genres",
    "countries",
    "languages",
    "tags",
    "directors",
    "studios",
];
const CANDIDATE: &[&str] = &[
    "provider",
    "id",
    "title",
    "original_title",
    "match_titles",
    "year",
    "original_languages",
    "cover_url",
];
const CHAPTER: &[&str] = &[
    "id",
    "url",
    "date",
    "number",
    "season",
    "title",
    "title_cn",
    "title_original",
    "description",
    "runtime_minutes",
];
const SOURCE: &[&str] = &["provider", "url", "status", "note"];
const RECORD: &[&str] = &[
    "schema_version",
    "media_type",
    "query",
    "metadata_languages",
    "source_files",
];
const RATING: &[&str] = &["value", "scale", "count"];

fn take(row: &mut Vec<Value>, v: &mut Value, keys: &[&str]) {
    for &key in keys {
        let known = v.get(key).is_some_and(|x| {
            !x.is_null()
                && !x.is_object()
                && x.as_array().is_none_or(|a| a.iter().all(Value::is_string))
        });
        let mut value = if known {
            v.as_object_mut().unwrap().remove(key).unwrap()
        } else {
            Value::Null
        };
        if matches!(
            key,
            "year" | "episode_count" | "runtime_minutes" | "count" | "season"
        ) && let Some(number) = value.as_f64()
            && number.fract() == 0.0
            && number.abs() <= i32::MAX as f64
        {
            value = json!(number as i32);
        }
        row.push(value);
    }
}

fn keep(value: &mut Value, key: &str, child: Value) {
    if !child.as_object().is_some_and(|v| v.is_empty()) {
        value[key] = child;
    }
}

#[derive(Default)]
struct Snapshots {
    rows: Vec<Value>,
    episodes: Vec<Value>,
}

impl Snapshots {
    fn split(&mut self, id: &Value, n: usize, source: &mut Value) {
        let mut row = vec![id.clone(), json!(n)];
        if n == 0 {
            row.extend([const { Value::Null }; 4]);
        } else {
            take(&mut row, source, SOURCE);
        }
        let present = source["fields"].is_object();
        let mut fields = source.as_object_mut().and_then(|o| o.remove("fields"));
        let v = fields.get_or_insert_with(|| json!({}));
        row.extend([json!(present), json!(v["episodes"].is_array())]);
        row.extend(RATING_FIELDS.map(|name| json!(v[name].is_object())));
        take(&mut row, v, FIELDS);
        for name in RATING_FIELDS {
            if let Some(mut rating) = v.as_object_mut().and_then(|obj| obj.remove(name)) {
                take(&mut row, &mut rating, RATING);
                keep(v, name, rating);
            } else {
                row.extend([const { Value::Null }; 3]);
            }
        }
        if let Some(list) = v.get_mut("episodes").and_then(Value::as_array_mut) {
            for (i, ep) in list.iter_mut().enumerate() {
                let mut data = vec![id.clone(), json!(n), json!(i + 1)];
                take(&mut data, ep, CHAPTER);
                self.episodes.push(Value::Array(data));
            }
            if list
                .iter()
                .all(|e| e.as_object().is_some_and(|m| m.is_empty()))
            {
                v.as_object_mut().unwrap().remove("episodes");
            }
        }
        keep(source, "fields", v.take());
        self.rows.push(Value::Array(row));
    }
}

pub(super) async fn store(c: &mut Conn, id: &Value, output: &Value) -> QueryResult<()> {
    let job = id.as_str().unwrap();
    sql_query("DELETE FROM mymedia.harvest_choice WHERE job_id=$1::uuid")
        .bind::<Text, _>(job)
        .execute(c)
        .await?;
    sql_query("DELETE FROM mymedia.harvest_record WHERE job_id=$1::uuid")
        .bind::<Text, _>(job)
        .execute(c)
        .await?;
    let mut choices = vec![];
    let mut choice_extra = vec![];
    for (i, v) in output["candidates"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let mut v = v.clone();
        let mut row = vec![id.clone(), json!(i + 1)];
        take(&mut row, &mut v, CANDIDATE);
        db::properties(&mut choice_extra, &row[..2], &v);
        choices.push(Value::Array(row));
    }
    db::insert(c,"INSERT INTO mymedia.harvest_choice(job_id,position,provider,id,title,original_title,match_titles,year,original_languages,cover_url)",&["uuid", "integer", "text", "text", "text", "text", "text[]", "integer", "text[]", "text"],&choices).await?;
    db::insert(c,"INSERT INTO mymedia.choice_property(job_id,position,ordinal,path,kind,string_value,number_value,boolean_value)",&["uuid", "integer", "integer", "text[]", "text", "text", "numeric", "boolean"],&choice_extra).await?;
    let mut record = output["record"].clone();
    if !record.is_object() {
        return Ok(());
    }
    let mut row = vec![id.clone()];
    take(&mut row, &mut record, RECORD);
    let obj = record.as_object_mut().unwrap();
    if obj.get("work_id").is_some_and(Value::is_string) {
        obj.remove("work_id");
    }
    let mut identity = if obj.get("identity").is_some_and(Value::is_object) {
        obj.remove("identity")
    } else {
        None
    };
    let present = identity.as_ref().is_some_and(Value::is_object);
    take(
        &mut row,
        identity.get_or_insert(Value::Null),
        &["provider", "id"],
    );
    if let Some(v) = identity.filter(|_| present) {
        keep(&mut record, "identity", v);
    }
    row.extend([json!(present), json!(record["sources"].is_array())]);
    let mut data = Snapshots::default();
    data.split(id, 0, &mut record);
    if let Some(sources) = record.get_mut("sources").and_then(Value::as_array_mut) {
        for (i, source) in sources.iter_mut().enumerate() {
            data.split(id, i + 1, source);
        }
        if sources
            .iter()
            .all(|s| s.as_object().is_some_and(|m| m.is_empty()))
        {
            record.as_object_mut().unwrap().remove("sources");
        }
    }
    let mut extras = vec![];
    db::properties(&mut extras, std::slice::from_ref(id), &record);
    db::insert(c,"INSERT INTO mymedia.harvest_record(
            job_id,schema_version,media_type,query,metadata_languages,source_files,identity_provider,
            identity_id,has_identity,has_sources)",&["uuid", "integer", "text", "text", "text[]", "text[]", "text", "text", "boolean", "boolean"],&[Value::Array(row)]).await?;
    db::insert(c,"INSERT INTO mymedia.harvest_snapshot(
            job_id,position,provider,url,status,note,has_fields,
            has_episodes,has_rating,has_imdb_rating,title,original_title,original_languages,cover_url,
            backdrop_url,imdb_id,tmdb_id,bangumi_id,tvmaze_id,dvd_id,content_id,
            title_original,title_en,description,description_original,overview,synopsis,release_date,
            end_date,year,episode_count,runtime_minutes,actors,actresses,voice_actors,
            other_cast,genres,countries,languages,tags,directors,studios,
            rating_value,rating_scale,rating_count,imdb_rating_value,imdb_rating_scale,imdb_rating_count)",&["uuid", "integer", "text", "text", "text", "text", "boolean", "boolean", "boolean", "boolean", "text", "text", "text[]", "text", "text", "text", "text", "text", "text", "text", "text", "text", "text", "text", "text", "text", "text", "text", "text", "integer", "integer", "integer", "text[]", "text[]", "text[]", "text[]", "text[]", "text[]", "text[]", "text[]", "text[]", "text[]", "numeric", "numeric", "numeric", "numeric", "numeric", "numeric"],&data.rows).await?;
    db::insert(
        c,
        "INSERT INTO mymedia.harvest_chapter(
            job_id,source_position,position,id,url,date,number,
            season,title,title_cn,title_original,description,runtime_minutes)",
        &[
            "uuid", "integer", "integer", "bigint", "text", "text", "numeric", "integer", "text",
            "text", "text", "text", "integer",
        ],
        &data.episodes,
    )
    .await?;
    db::insert(c,"INSERT INTO mymedia.record_property(job_id,ordinal,path,kind,string_value,number_value,boolean_value)",&["uuid", "integer", "text[]", "text", "text", "numeric", "boolean"],&extras).await?;
    Ok(())
}

fn copy(data: &Value, keys: &[&str]) -> Value {
    let mut result = json!({});
    for &k in keys {
        if !data[k].is_null() {
            result[k] = data[k].clone();
        }
    }
    result
}

pub(super) async fn read(c: &mut Conn, mut result: Value) -> QueryResult<Value> {
    let id = result["job_id"].as_str().unwrap().to_owned();
    let mut episodes = HashMap::<i64, Vec<Value>>::new();
    for r in sql_query("SELECT * FROM mymedia.harvest_chapter WHERE job_id=$1::uuid ORDER BY source_position,position").bind::<Text,_>(&id).load::<ValueRow>(c).await?{
        episodes.entry(r.data["source_position"].as_i64().unwrap()).or_default().push(copy(&r.data,CHAPTER));
    }
    let mut record = copy(&result, RECORD);
    if !result["work_id"].is_null() {
        record["work_id"] = result["work_id"].take();
    }
    if result["has_identity"] == true {
        record["identity"] = json!({});
        for key in ["provider", "id"] {
            let k = format!("identity_{key}");
            if !result[&k].is_null() {
                record["identity"][key] = result[&k].take();
            }
        }
    }
    let mut sources = vec![];
    for r in
        sql_query("SELECT * FROM mymedia.harvest_snapshot WHERE job_id=$1::uuid ORDER BY position")
            .bind::<Text, _>(&id)
            .load::<ValueRow>(c)
            .await?
    {
        let v = r.data;
        let n = v["position"].as_i64().unwrap();
        let mut source = copy(&v, SOURCE);
        let target = if n == 0 { &mut record } else { &mut source };
        if v["has_fields"] == true {
            let mut fields = copy(&v, FIELDS);
            if v["has_episodes"] == true {
                fields["episodes"] = Value::Array(episodes.remove(&n).unwrap_or_default());
            }
            for key in RATING_FIELDS {
                if v[format!("has_{key}")] == true {
                    fields[key] = json!({});
                    for &k in RATING {
                        let val = &v[format!("{key}_{k}")];
                        if !val.is_null() {
                            fields[key][k] = val.clone();
                        }
                    }
                }
            }
            target["fields"] = fields;
        }
        if n > 0 {
            sources.push(source);
        }
    }
    if result["has_sources"] == true {
        record["sources"] = Value::Array(sources);
    }
    let rows =
        sql_query("SELECT * FROM mymedia.record_property WHERE job_id=$1::uuid ORDER BY ordinal")
            .bind::<Text, _>(&id)
            .load::<ValueRow>(c)
            .await?;
    db::restore(&mut record, ValueRow::list(rows))
        .map_err(diesel::result::Error::DeserializationError)?;
    Ok(record)
}

pub(super) async fn choices(
    c: &mut Conn,
    ids: &[String],
    rows: &mut [ValueRow],
) -> QueryResult<()> {
    let mut choices = HashMap::<String, Vec<Value>>::new();
    for r in sql_query("SELECT * FROM mymedia.harvest_choice WHERE job_id=ANY($1::uuid[]) ORDER BY job_id,position")
        .bind::<Array<Text>,_>(ids).load::<ValueRow>(c).await?{
        choices.entry(r.data["job_id"].as_str().unwrap().to_owned()).or_default().push(copy(&r.data,CANDIDATE));
    }
    for r in sql_query("SELECT * FROM mymedia.choice_property WHERE job_id=ANY($1::uuid[]) ORDER BY job_id,position,ordinal")
        .bind::<Array<Text>,_>(ids).load::<ValueRow>(c).await?{
        let id=r.data["job_id"].as_str().unwrap();
        let n=r.data["position"].as_u64().unwrap() as usize;
        if let Some(v)=choices.get_mut(id).and_then(|list|list.get_mut(n-1)){
            db::restore(v,Value::Array(vec![r.data])).map_err(diesel::result::Error::DeserializationError)?;
        }
    }
    let mut properties = HashMap::<String, Vec<Value>>::new();
    for row in sql_query(
        "SELECT * FROM mymedia.request_property WHERE id=ANY($1::uuid[]) ORDER BY id,ordinal",
    )
    .bind::<Array<Text>, _>(ids)
    .load::<ValueRow>(c)
    .await?
    {
        properties
            .entry(row.data["id"].as_str().unwrap().to_owned())
            .or_default()
            .push(row.data);
    }
    for row in rows {
        let id = row.data["id"].as_str().unwrap().to_owned();
        row.data["candidates"] = Value::Array(choices.remove(&id).unwrap_or_default());
        if let Some(extra) = properties.remove(&id) {
            db::restore(&mut row.data["request"], Value::Array(extra))
                .map_err(diesel::result::Error::DeserializationError)?;
        }
    }
    Ok(())
}
