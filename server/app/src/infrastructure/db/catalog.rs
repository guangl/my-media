//! Metadata relationships are loaded in batches, independently of the page size.
use super::{Conn, ValueRow, batch, insert, properties, restore};
use diesel::{
    QueryResult, sql_query,
    sql_types::{Array, Text},
};
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

const COLUMNS: &[(&str, &str, &str)] = &[
    ("title", "meta_title", "text"),
    ("original", "meta_original", "text"),
    ("summary", "meta_summary", "text"),
    ("date", "meta_date", "text"),
    ("filmingDate", "meta_filming_date", "text"),
    ("episodeTitle", "meta_episode_title", "text"),
    ("episodeSummary", "meta_episode_summary", "text"),
    ("seasonTitle", "meta_season_title", "text"),
    ("still", "meta_still", "text"),
    ("poster", "meta_poster", "text"),
    ("seasonPoster", "meta_season_poster", "text"),
    ("backdrop", "meta_backdrop", "text"),
    ("landscape", "meta_landscape", "text"),
    ("logo", "meta_logo", "text"),
    ("gallery", "meta_gallery", "text"),
    ("genres", "meta_genres", "text"),
    ("characters", "meta_characters", "text"),
    ("country", "meta_country", "text"),
    ("language", "meta_language", "text"),
    ("status", "meta_status", "text"),
    ("movieSeries", "meta_movie_series", "text"),
    ("mediaType", "meta_media_type", "text"),
    ("groupId", "meta_group_id", "text"),
    ("bangumiId", "meta_bangumi_id", "text"),
    ("_tmdbHint", "meta_tmdb_hint", "text"),
    ("_setMovie", "meta_set_movie", "text"),
    ("_setId", "meta_set_id", "text"),
    ("_episodeFallback", "meta_episode_fallback", "text"),
    ("_releaseName", "meta_release_name", "text"),
    ("_sourceAliases", "meta_source_aliases", "text"),
    ("aliases", "meta_aliases", "text"),
    ("rating", "meta_rating", "text"),
    ("votes", "meta_votes", "text"),
    ("_summarySource", "meta_summary_source", "text"),
    (
        "_episodeSummarySource",
        "meta_episode_summary_source",
        "text",
    ),
    ("cast", "meta_cast", "text"),
    ("voice_actors", "meta_voice_actors", "text"),
    ("actresses", "meta_actresses", "text"),
    ("actors", "meta_actors", "text"),
    ("other_cast", "meta_other_cast", "text"),
    ("tags", "meta_tags", "text"),
    ("companies", "meta_companies", "text"),
    ("distributors", "meta_distributors", "text"),
    ("voices", "meta_voices", "text"),
    ("directors", "meta_directors", "text"),
    ("classification", "meta_classification", "text"),
    ("runtime", "meta_runtime", "text"),
    ("duration", "meta_duration", "text"),
    ("resolution", "meta_resolution", "text"),
    ("episodeCount", "meta_episode_count", "text"),
    ("seasonCount", "meta_season_count", "text"),
    ("director", "meta_director", "text"),
    ("writer", "meta_writer", "text"),
    ("studio", "meta_studio", "text"),
    ("tagline", "meta_tagline", "text"),
    ("episodeAirDate", "episode_air_date", "date"),
    ("_automatic", "meta_automatic", "boolean"),
    ("_verifiedTitle", "meta_verified_title", "boolean"),
    ("_verifiedOriginal", "meta_verified_original", "boolean"),
    ("_inferredChapter", "meta_inferred_chapter", "boolean"),
];

const TRANSLATIONS: [&str; 3] = ["_machineSource", "_machine", "_machineTarget"];

pub(crate) async fn children(c: &mut Conn, sql: &str, ids: &[&str]) -> QueryResult<Vec<Value>> {
    let rows = sql_query(sql)
        .bind::<Array<Text>, _>(ids)
        .load::<ValueRow>(c)
        .await?;
    Ok(rows.into_iter().map(|r| r.data).collect())
}

pub(crate) async fn load(c: &mut Conn, rows: &mut [ValueRow]) -> QueryResult<()> {
    load_fields(c, rows, None).await
}

// Display-only responses use scalar columns and their extension values. Skip
// reconstructing credits, translations, provider identifiers and ratings.
pub(crate) async fn load_fields(
    c: &mut Conn,
    rows: &mut [ValueRow],
    display: Option<fn(&str) -> bool>,
) -> QueryResult<()> {
    let ids = rows
        .iter()
        .filter_map(|r| r.data["id"].as_str())
        .collect::<Vec<_>>();
    if ids.is_empty() {
        return Ok(());
    }
    let include = display.unwrap_or(|_| true);
    let mut fields = HashMap::<String, Value>::new();
    let sql = format!(
        "SELECT id,{} FROM mymedia.catalog_item WHERE id=ANY($1::uuid[])",
        COLUMNS
            .iter()
            .filter(|(key, _, _)| include(key))
            .map(|(key, col, _)| format!("{col} AS \"{key}\""))
            .collect::<Vec<_>>()
            .join(",")
    );
    for mut v in children(c, &sql, &ids).await? {
        let id = v.as_object_mut().unwrap().remove("id").unwrap();
        v.as_object_mut().unwrap().retain(|_, x| !x.is_null());
        fields.insert(id.as_str().unwrap().to_owned(), v);
    }
    let properties = "SELECT * FROM mymedia.catalog_property
        WHERE item_id=ANY($1::uuid[]) ORDER BY item_id,ordinal";
    for v in children(c, properties, &ids).await? {
        if v["path"][0].as_str().is_none_or(include) {
            restore(parent(&mut fields, &v), Value::Array(vec![v]))
                .map_err(diesel::result::Error::DeserializationError)?;
        }
    }
    if display.is_none() {
        for v in children(c,"SELECT item_id,provider,external_id FROM mymedia.catalog_identifier WHERE item_id=ANY($1::uuid[])",&ids).await?{
            parent(&mut fields,&v)[v["provider"].as_str().unwrap()]=v["external_id"].clone();
        }
        for v in children(c,"SELECT item_id,provider,score,votes FROM mymedia.catalog_rating WHERE item_id=ANY($1::uuid[])",&ids).await?{
            let p=v["provider"].as_str().unwrap();
            for (suffix,col) in [("Score","score"),("Votes","votes")]{
                if !v[col].is_null(){parent(&mut fields,&v)[format!("{p}{suffix}")]=v[col].clone();}
            }
        }
        for v in children(c,"SELECT item_id,field,source_text,translated,target_language FROM mymedia.catalog_translation WHERE item_id=ANY($1::uuid[])",&ids).await?{
            for (k,col) in TRANSLATIONS.into_iter().zip(["source_text","translated","target_language"]){
                if !v[col].is_null(){parent(&mut fields,&v)[k][v["field"].as_str().unwrap()]=v[col].clone();}
            }
        }
        let mut credits=children(c,"SELECT item_id,position,person_id AS id,name,role,character_name AS \"character\" FROM mymedia.catalog_credit WHERE item_id=ANY($1::uuid[]) ORDER BY item_id,position",&ids).await?;
        if !credits.is_empty() {
            with_properties(c, "credit_property", &ids, &mut credits).await?;
            for mut v in credits {
                let list = parent(&mut fields, &v)
                    .as_object_mut()
                    .unwrap()
                    .entry("_credits")
                    .or_insert(json!([]));
                let obj = v.as_object_mut().unwrap();
                obj.remove("item_id");
                obj.remove("position");
                list.as_array_mut().unwrap().push(v);
            }
        }
    }
    for row in rows {
        if let Some(id) = row.data["id"].as_str() {
            row.data["fields"] = fields.get(id).cloned().unwrap_or_else(|| json!({}));
        }
    }
    Ok(())
}

fn parent<'a>(map: &'a mut HashMap<String, Value>, v: &Value) -> &'a mut Value {
    map.entry(v["item_id"].as_str().unwrap().to_owned())
        .or_insert_with(|| json!({}))
}

pub(crate) async fn with_properties(
    c: &mut Conn,
    table: &str,
    ids: &[&str],
    rows: &mut [Value],
) -> QueryResult<()> {
    let sql = format!(
        "SELECT * FROM mymedia.{table} WHERE item_id=ANY($1::uuid[]) ORDER BY item_id,position,ordinal"
    );
    let key = |v: &Value| {
        (
            v["item_id"].as_str().unwrap().to_owned(),
            v["position"].as_i64().unwrap(),
        )
    };
    let mut extra = HashMap::<_, Vec<Value>>::new();
    for v in children(c, &sql, ids).await? {
        extra.entry(key(&v)).or_default().push(v);
    }
    for v in rows {
        v.as_object_mut().unwrap().retain(|_, x| !x.is_null());
        if let Some(list) = extra.remove(&key(v)) {
            restore(v, Value::Array(list)).map_err(diesel::result::Error::DeserializationError)?;
        }
    }
    Ok(())
}

pub(crate) async fn store(c: &mut Conn, changes: &[(Value, Value)]) -> QueryResult<()> {
    for chunk in changes.chunks(500) {
        let ids = chunk
            .iter()
            .map(|(id, _)| id.as_str().unwrap())
            .collect::<Vec<_>>();
        for table in [
            "catalog_property",
            "catalog_identifier",
            "catalog_credit",
            "catalog_translation",
            "catalog_rating",
        ] {
            sql_query(format!(
                "DELETE FROM mymedia.{table} WHERE item_id=ANY($1::uuid[])"
            ))
            .bind::<Array<Text>, _>(&ids)
            .execute(c)
            .await?;
        }
        let mut data = Data::default();
        for (id, fields) in chunk {
            data.split(id, fields.clone());
        }
        data.save(c).await?;
    }
    Ok(())
}

#[derive(Default)]
struct Data {
    columns: Vec<Value>,
    identifiers: Vec<Value>,
    ratings: Vec<Value>,
    translations: Vec<Value>,
    credits: Vec<Value>,
    credit_properties: Vec<Value>,
    extra: Vec<Value>,
}

impl Data {
    fn split(&mut self, id: &Value, mut fields: Value) {
        let map = fields.as_object_mut().expect("metadata object");
        let mut columns = vec![id.clone()];
        for &(key, _, ty) in COLUMNS {
            let valid = map.get(key).is_some_and(|v| match ty {
                "boolean" => v.is_boolean(),
                "date" => v.as_str().is_some_and(|s| {
                    s.len() == 10
                        && !s.starts_with("0000")
                        && chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
                }),
                _ => v.is_string(),
            });
            columns.push(if valid {
                map.remove(key).unwrap()
            } else {
                Value::Null
            });
        }
        self.columns.push(Value::Array(columns));
        let mut ratings = BTreeMap::<String, [Value; 2]>::new();
        let mut translations = BTreeMap::<String, [Value; 3]>::new();
        map.retain(|k, v| {
            if v.is_string() {
                if metadata_core::catalog::IDENTIFIERS.contains(&k.as_str()) {
                    self.identifiers.push(json!([id, k, v]));
                    return false;
                }
                for (i, suffix) in ["Score", "Votes"].iter().enumerate() {
                    if let Some(p) = k.strip_suffix(suffix)
                        && !p.is_empty()
                        && p.bytes().all(|b| b.is_ascii_alphanumeric())
                    {
                        ratings.entry(p.to_owned()).or_default()[i] = v.take();
                        return false;
                    }
                }
            }
            if let Some(i) = TRANSLATIONS.iter().position(|&name| name == k)
                && let Some(entries) = v.as_object_mut()
            {
                entries.retain(|field, value| {
                    if !value.is_string() {
                        return true;
                    }
                    translations.entry(field.clone()).or_default()[i] = value.take();
                    false
                });
            }
            if k == "_credits"
                && let Some(list) = v.as_array_mut()
                && !list.is_empty()
                && list.iter().all(Value::is_object)
            {
                for (i, credit) in list.iter_mut().enumerate() {
                    let mut row = vec![id.clone(), json!(i + 1)];
                    let obj = credit.as_object_mut().unwrap();
                    for col in ["id", "name", "role", "character"] {
                        row.push(if obj.get(col).is_some_and(Value::is_string) {
                            obj.remove(col).unwrap()
                        } else {
                            Value::Null
                        });
                    }
                    if !obj.is_empty() {
                        properties(&mut self.credit_properties, &row[..2], credit);
                    }
                    self.credits.push(Value::Array(row));
                }
                return false;
            }
            true
        });
        for (p, [score, votes]) in ratings {
            self.ratings.push(json!([id, p, score, votes]));
        }
        for (field, [source, text, target]) in translations {
            self.translations
                .push(json!([id, field, source, text, target]));
        }
        if !map.is_empty() {
            properties(&mut self.extra, std::slice::from_ref(id), &fields);
        }
    }
    async fn save(self, c: &mut Conn) -> QueryResult<()> {
        let mut types = vec!["uuid"];
        types.extend(COLUMNS.iter().map(|x| x.2));
        let cols = COLUMNS.iter().map(|x| x.1).collect::<Vec<_>>();
        let assignments = cols
            .iter()
            .map(|k| format!("{k}=v.{k}"))
            .collect::<Vec<_>>()
            .join(",");
        let placeholders = types
            .iter()
            .enumerate()
            .map(|(i, t)| format!("${}::{t}", i + 1))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "UPDATE mymedia.catalog_item c SET changed_at=now(),{assignments} FROM (VALUES ({placeholders})) v(id,{}) WHERE c.id=v.id",
            cols.join(",")
        );
        batch(&sql, &[], &types, &self.columns)?.execute(c).await?;
        insert(
            c,
            "INSERT INTO mymedia.catalog_identifier(item_id,provider,external_id)",
            &["uuid", "text", "text"],
            &self.identifiers,
        )
        .await?;
        insert(
            c,
            "INSERT INTO mymedia.catalog_rating(item_id,provider,score,votes)",
            &["uuid", "text", "text", "text"],
            &self.ratings,
        )
        .await?;
        insert(c,"INSERT INTO mymedia.catalog_translation(item_id,field,source_text,translated,target_language)",&["uuid","text","text","text","text"],&self.translations).await?;
        insert(c,"INSERT INTO mymedia.catalog_credit(item_id,position,person_id,name,role,character_name)",&["uuid","integer","text","text","text","text"],&self.credits).await?;
        insert(c,"INSERT INTO mymedia.credit_property(item_id,position,ordinal,path,kind,string_value,number_value,boolean_value)",&["uuid","integer","integer","text[]","text","text","numeric","boolean"],&self.credit_properties).await?;
        insert(c,"INSERT INTO mymedia.catalog_property(item_id,ordinal,path,kind,string_value,number_value,boolean_value)",&["uuid","integer","text[]","text","text","numeric","boolean"],&self.extra).await?;
        Ok(())
    }
}

pub(crate) async fn properties_for(
    c: &mut Conn,
    table: &str,
    rows: Vec<ValueRow>,
) -> QueryResult<Vec<ValueRow>> {
    let mut data = rows
        .into_iter()
        .filter(|r| !r.data["position"].is_null())
        .map(|r| r.data)
        .collect::<Vec<_>>();
    let ids = data
        .iter()
        .map(|v| v["item_id"].as_str().unwrap().to_owned())
        .collect::<std::collections::BTreeSet<_>>();
    if !ids.is_empty() {
        with_properties(
            c,
            table,
            &ids.iter().map(String::as_str).collect::<Vec<_>>(),
            &mut data,
        )
        .await?;
    }
    Ok(data.into_iter().map(|data| ValueRow { data }).collect())
}
