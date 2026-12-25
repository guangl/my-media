use super::{CAST_FIELDS, Target, string};
use crate::db::TextRow;
use crate::db::{self, Db, Result, invalid};
use diesel::{
    result::Error,
    sql_query,
    sql_types::{Bool, Text},
};
use diesel_async::{AsyncConnection, RunQueryDsl};
use serde_json::{Value, json};
use std::collections::HashSet;

pub(super) fn patch(record: &Value, season: &str, episode: &str) -> Value {
    let f = &record["fields"];
    let mut out = json!({});
    for (key, source) in [
        ("title", "title"),
        ("title", "title_ja"),
        ("title", "title_en"),
        ("original", "title_original"),
        ("summary", "description"),
        ("date", "release_date"),
        ("ended", "end_date"),
        ("country", "countries"),
        ("language", "original_languages"),
        ("directors", "directors"),
        ("companies", "studio"),
        ("movieSeries", "series"),
        ("tags", "tags"),
        ("genres", "genres"),
        ("aliases", "aliases"),
        ("status", "status"),
        ("classification", "official_rating"),
        ("imdb", "imdb_id"),
        ("wikidata", "wikidata_id"),
        ("poster", "cover_url"),
        ("backdrop", "backdrop_url"),
        ("logo", "logo_url"),
    ] {
        let val = &f[source];
        let text = if let Some(list) = val.as_array() {
            list.iter()
                .map(string)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("、")
        } else {
            string(val)
        };
        if !text.is_empty() && text.len() <= 16384 && out[key].is_null() {
            out[key] = json!(text);
        }
    }
    let mut seen = HashSet::new();
    let actors = CAST_FIELDS
        .into_iter()
        .flat_map(|key| {
            f[key].as_str().into_iter().chain(
                f[key]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str),
            )
        })
        .map(str::trim)
        .filter(|name| !name.is_empty() && seen.insert(*name))
        .collect::<Vec<_>>()
        .join("、");
    if !actors.is_empty() && actors.len() <= 16384 {
        out["actors"] = json!(actors);
    }
    for (key, value) in [("rating", "value"), ("votes", "count")] {
        let text = string(&f["rating"][value]);
        if !text.is_empty() {
            out[key] = json!(text);
        }
    }
    if let (Ok(s), Ok(e)) = (season.parse::<u64>(), episode.parse::<u64>()) {
        let mut matches = f["episodes"].as_array().into_iter().flatten().filter(|ep| {
            ep["number"] == e
                && (ep["season"] == s
                    || (s > 0
                        && ep["season"].is_null()
                        && record["identity"]["provider"] == "bangumi"))
        });
        if let Some(ep) = matches.next()
            && matches.next().is_none()
        {
            for (key, value) in [
                ("episodeTitle", "title"),
                ("episodeSummary", "description"),
                ("episodeAirDate", "date"),
                ("still", "still_url"),
            ] {
                let text = string(&ep[value]);
                if !text.is_empty() {
                    out[key] = json!(text);
                }
            }
        }
    }
    out
}

pub(super) async fn save(pool: &Db, v: &Value) -> Result<Value> {
    let mut ids = v["ids"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![v["id"].clone()]);
    if ids.is_empty() || ids.len() > 100 || (ids.len() > 1 && v.get("targets").is_some()) {
        return Err(invalid("请选择 1 至 100 个结果，并按原条目写入"));
    }
    ids.sort_by_key(string);
    let mut conn = db::connection(pool).await?;
    conn.transaction::<_, Error, _>(async |c| {
        let mut count = 0;
        for id in ids {
            count += save_record(c, &string(&v["library"]), &string(&id), v).await?;
        }
        Ok(json!({"count":count}))
    })
    .await
    .map_err(|_| invalid("条目已变化、离线或已有其他匹配，整批未写入。请刷新选择或明确替换。"))
}

async fn save_record(
    c: &mut diesel_async::AsyncPgConnection,
    library: &str,
    id: &str,
    v: &Value,
) -> diesel::QueryResult<usize> {
    let data = sql_query(
        "SELECT json_build_object('record',record,'targets',request->'targets')::text data
        FROM mymedia.harvest WHERE id=$1::uuid AND library=$2::uuid AND status='done' FOR UPDATE",
    )
    .bind::<Text, _>(id)
    .bind::<Text, _>(library)
    .get_result::<TextRow>(c)
    .await?;
    let mut data: Value =
        serde_json::from_str(&data.data).map_err(|_| Error::RollbackTransaction)?;
    let mut targets: Vec<Target> = serde_json::from_value(
        v.get("targets")
            .cloned()
            .unwrap_or_else(|| data["targets"].take()),
    )
    .map_err(|_| Error::RollbackTransaction)?;
    if targets.is_empty() || targets.len() > 500 {
        return Err(Error::RollbackTransaction);
    }
    let record = &data["record"];
    let identity = &record["identity"];
    let (provider, external) = if identity.is_null() {
        ("local".to_owned(), String::new())
    } else {
        (string(&identity["provider"]), string(&identity["id"]))
    };
    let replace = v["replace"] == true;
    targets.sort_by(|a, b| a.id.cmp(&b.id));
    for target in &targets {
        let row=sql_query("SELECT json_build_array(season,episode,c.provider,external_id,fields->>'groupId',l.language,fields->>'summary')::text data
            FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
            WHERE library_id=$1::uuid AND c.id=$2::uuid AND revision=$3::bigint AND NOT removed
            AND NOT l.retired AND l.kind IN ('movie','series','anime','documentary')
            AND NOT (root=ANY(l.unavailable)) AND missing_since IS NULL AND problem='' FOR UPDATE OF c")
            .bind::<Text,_>(library).bind::<Text,_>(&target.id).bind::<Text,_>(&target.revision)
            .get_result::<TextRow>(c).await?;
        let info: Value =
            serde_json::from_str(&row.data).map_err(|_| Error::RollbackTransaction)?;
        let changed = (info[2] != provider || info[3] != external) && !string(&info[3]).is_empty();
        if changed && !replace {
            return Err(Error::RollbackTransaction);
        }
        // A custom episode order cannot safely use the provider's default numbering.
        let mut fields = if string(&info[4]).is_empty() {
            patch(record, &string(&info[0]), &string(&info[1]))
        } else {
            patch(record, "", "")
        };
        let language = string(&info[5]);
        if provider == "av" && (language.starts_with("zh") || language.starts_with("ja")) {
            let previous = if changed {
                Value::Null
            } else {
                json!({"summary":info[6]})
            };
            fields["summary"] = json!(super::private::private_summary(
                &language,
                None,
                &record["fields"],
                &previous
            ));
        }
        sql_query(include_str!("write.sql"))
            .bind::<Text, _>(&target.id)
            .bind::<Text, _>(fields.to_string())
            .bind::<Text, _>(&provider)
            .bind::<Text, _>(&external)
            .bind::<Bool, _>(changed)
            .bind::<Bool, _>(replace)
            .execute(c)
            .await?;
    }
    sql_query("UPDATE mymedia.harvest SET applied=now() WHERE id=$1::uuid")
        .bind::<Text, _>(id)
        .execute(c)
        .await?;
    Ok(targets.len())
}
