use super::{cards, inventory, order};
use crate::infrastructure::db;
use crate::infrastructure::db::{Result, ValueRow, invalid, offline};
use crate::mymedia::v1::{CatalogItem, CatalogRequest, CatalogResponse, FieldValue};
use diesel::pg::Pg;
use diesel::sql_types::{Array, Bool, Integer, Nullable, Text};
use diesel::{QueryableByName, sql_query};
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(QueryableByName)]
struct Stats {
    #[diesel(sql_type=Text)]
    provider: String,
    #[diesel(sql_type=Integer)]
    total: i32,
    #[diesel(sql_type=Integer)]
    pending: i32,
}

fn criteria(r: &CatalogRequest) -> Result<Vec<(String, String)>> {
    let mut rules = serde_json::Map::new();
    for field in &r.criteria {
        let v = field.value.trim();
        let valid = match field.key.as_str() {
            "actressId" => db::uuid(v),
            "workKey" => v.starts_with(&format!("{}/", r.library_id)) && !r.library_id.is_empty(),
            "season" => v.parse::<u16>().is_ok(),
            "year" => v.len() == 4 && v.bytes().all(|b| b.is_ascii_digit()),
            "decade" => v.len() == 4 && v.ends_with('0') && v.bytes().all(|b| b.is_ascii_digit()),
            "ratingSource" => metadata_core::catalog::RATING_SOURCES.contains(&v),
            "range" => matches!(v, "dolbyVision" | "hdr10plus" | "hlg" | "pq"),
            "resolution" => matches!(v, "4k" | "1080p" | "720p" | "sd"),
            "gaps" | "sidecar" | "favorite" | "versions" | "hdr" | "mandarin" => {
                matches!(v, "yes" | "no")
            }
            "chinese" => matches!(v, "yes" | "no" | "unknown" | "hard" | "track"),
            "watch" => matches!(v, "watched" | "new" | "progress"),
            "status" => matches!(v, "ended" | "ongoing"),
            "minRating" | "maxRating" => v.parse::<f64>().is_ok_and(|n| (0.0..=10.0).contains(&n)),
            "genres" | "tags" | "companies" | "distributors" | "actors" | "directors"
            | "voices" | "provider" | "technical" | "audio" | "video" | "country" | "language" => {
                true
            }
            _ => false,
        };
        if !valid
            || v.is_empty()
            || v.len() > 256
            || v.contains('\0')
            || !r.contents_id.is_empty()
            || rules.insert(field.key.clone(), json!(v)).is_some()
        {
            return Err(invalid("请检查筛选条件"));
        }
    }
    if let (Some(low), Some(high)) = (rules.get("minRating"), rules.get("maxRating"))
        && low.as_str().and_then(|v| v.parse::<f64>().ok())
            > high.as_str().and_then(|v| v.parse::<f64>().ok())
    {
        return Err(invalid("最低评分不能超过最高评分"));
    }
    Ok(rules
        .into_iter()
        .map(|(k, v)| (k, v.as_str().unwrap().to_owned()))
        .collect())
}

async fn gap_keys(
    c: &mut db::Conn,
    library: &str,
    rules: &[(String, String)],
) -> Result<Option<Vec<String>>> {
    if !rules.iter().any(|(key, _)| key == "gaps") {
        return Ok(None);
    }
    let mut keys = Vec::new();
    let libraries = if library.is_empty() {
        sql_query("SELECT id::text AS data FROM mymedia.library WHERE NOT retired")
            .load::<db::TextRow>(c)
            .await
            .map_err(offline)?
            .into_iter()
            .map(|r| r.data)
            .collect()
    } else {
        vec![library.to_owned()]
    };
    for lib in libraries {
        if let Some(groups) = inventory::missing(c, &lib, true).await? {
            for row in groups["works"].as_array().into_iter().flatten() {
                let series = row["series"].as_str().unwrap_or_default();
                let year = row["year"].as_str().unwrap_or_default();
                keys.push(format!("{lib}/{}/{series}{year}", series.chars().count()));
            }
        }
    }
    Ok(Some(keys))
}

// Use a single array bind even if thousands of works have missing episodes.
fn filtered_query(template: &str, bound: usize, rules: usize, gaps: bool) -> String {
    let sql = db::values(
        &db::projection::render(template),
        bound,
        &["text", "text"],
        rules,
    );
    if gaps {
        sql.replace(
            "/* gap keys */ARRAY[]::text[]",
            &format!("${}::text[]", bound + 2 * rules + 1),
        )
    } else {
        sql
    }
}
pub(crate) async fn filters(
    pool: &db::Db,
    search: &crate::library::search::Search,
    request: CatalogRequest,
) -> Result<Vec<Value>> {
    if !crate::infrastructure::db::uuid(&request.library_id) {
        return Err(invalid("请选择媒体库"));
    }
    let rules = criteria(&request)?;
    let gaps = gap_keys(
        &mut *db::connection(pool).await?,
        &request.library_id,
        &rules,
    )
    .await?;
    let query = request.query.trim();
    let candidates = search.candidates(pool, &request.library_id, query).await;
    let mut query_sql = sql_query(filtered_query(
        &order::filter_sql(),
        3,
        rules.len(),
        gaps.is_some(),
    ))
    .bind::<Text, _>(&request.library_id)
    .bind::<Nullable<Array<Text>>, _>(candidates)
    .bind::<Text, _>(query)
    .into_boxed::<Pg>();
    for (key, value) in rules {
        query_sql = query_sql.bind::<Text, _>(key).bind::<Text, _>(value);
    }
    if let Some(keys) = gaps {
        query_sql = query_sql.bind::<Array<Text>, _>(keys);
    }
    let rows = query_sql
        .load::<ValueRow>(&mut *db::connection(pool).await?)
        .await
        .map_err(offline)?;
    Ok(rows.into_iter().map(|r| r.data).collect())
}

fn visible_field(key: &str, episode: bool, display: bool) -> bool {
    match key {
        "episodeTitle" | "episodeAirDate" | "still" | "duration" | "runtime" | "year"
        | "resolution" => true,
        "episodeSummary" | "_episodeSummarySource" => !display,
        "_machine" | "_machineSource" | "_machineTarget" | "_verifiedTitle"
        | "_verifiedOriginal" => false,
        "title" | "original" | "date" | "country" | "genres" | "rating" | "status" | "poster"
        | "backdrop" | "logo" | "episodeCount" | "seasonCount" => !episode,
        _ => !episode && !display,
    }
}

fn catalog_item(mut row: Value, episode: bool, display: bool) -> Result<CatalogItem> {
    if let Some(note) = row["reason"].as_str() {
        row["reason"] = json!(metadata_core::catalog::display_note(note));
    }
    if let Value::Object(fields) = row["fields"].take() {
        row["fields"] = fields
            .into_iter()
            .map(|(key, value)| {
                let text = match value {
                    Value::String(s) => s,
                    Value::Null => String::new(),
                    other => other.to_string(),
                };
                json!({"key":key,"value":text})
            })
            .collect();
    }
    if let Some(fields) = row["fields"].as_array_mut() {
        fields.retain(|field| {
            let key = field["key"].as_str().unwrap_or_default();
            visible_field(key, episode, display)
        });
    }
    let data = row.as_object_mut().unwrap();
    let id = data.remove("resume_id").unwrap_or_default();
    let position = data.remove("resume_position");
    let watched = data.remove("resume_watched");
    let duration = data.remove("resume_duration");
    if !id.is_null() {
        row["progress"] =
            json!({"itemId":id,"position":position,"watched":watched,"duration":duration});
    }
    serde_json::from_value(row).map_err(offline)
}

async fn actress_credits(conn: &mut db::Conn, rows: &mut [ValueRow]) -> diesel::QueryResult<()> {
    let ids = rows
        .iter()
        .filter(|r| r.data["fields"]["actresses"].is_string())
        .filter_map(|r| r.data["id"].as_str())
        .collect::<Vec<_>>();
    if ids.is_empty() {
        return Ok(());
    }
    let mut credits = HashMap::<String, Vec<Value>>::new();
    for mut row in db::catalog::children(
        conn,
        "SELECT i.item_id,p.id,p.display_name AS name
        FROM mymedia.av_actress_item i JOIN mymedia.av_actress p ON p.id=i.actress_id
        WHERE i.item_id=ANY($1::uuid[]) ORDER BY i.item_id,i.position",
        &ids,
    )
    .await?
    {
        let id = row.as_object_mut().unwrap().remove("item_id").unwrap();
        credits
            .entry(id.as_str().unwrap().to_owned())
            .or_default()
            .push(row);
    }
    for row in rows {
        if let Some(list) = row.data["id"].as_str().and_then(|id| credits.remove(id)) {
            row.data["fields"]["_actressCredits"] = Value::Array(list);
        }
    }
    Ok(())
}

pub async fn list(
    pool: &db::Db,
    search: &crate::library::search::Search,
    mut r: CatalogRequest,
) -> Result<CatalogResponse> {
    let rules = criteria(&r)?;
    let query = r.query.trim();
    let by_ids = !r.item_ids.is_empty();
    if r.episode_index && (r.exact_series.is_empty() || r.sort != "last_watch_desc") {
        return Err(invalid("分集索引需要指定剧集和观看顺序"));
    }
    if by_ids {
        if r.item_ids.len() > 50
            || !r.library_id.is_empty()
            || r.all_libraries
            || !query.is_empty()
            || !r.contents_id.is_empty()
            || !r.sort.is_empty()
            || !r.after.is_empty()
            || !r.exact_series.is_empty()
            || r.item_ids
                .iter()
                .any(|id| !crate::infrastructure::db::uuid(id))
        {
            return Err(invalid("请按每页最多 50 个条目读取"));
        }
    } else if r.all_libraries {
        if !r.library_id.is_empty()
            || query.is_empty()
            || !r.contents_id.is_empty()
            || !r.exact_series.is_empty()
            || !r.sort.is_empty()
        {
            return Err(invalid(
                "跨库搜索需要关键词，且不支持指定媒体库、系列或路径排序",
            ));
        }
    } else if r.library_id.is_empty() {
        return Err(invalid("请选择媒体库"));
    }
    let series_view = r.search_group == "series"
        && !r.library_id.is_empty()
        && r.sort.is_empty()
        && r.contents_id.is_empty()
        && r.exact_series.is_empty();
    let work_wall = r.search_group == "work" && query.is_empty() && r.sort == "added_desc";
    if !series_view
        && !r.search_group.is_empty()
        && ((!work_wall && (query.is_empty() || !r.sort.is_empty()))
            || !r.exact_series.is_empty()
            || !r.contents_id.is_empty()
            || !matches!(
                r.search_group.as_str(),
                "work" | "episode" | "person" | "character"
            ))
    {
        return Err(invalid("搜索分类无效"));
    }
    if !r.contents_id.is_empty() {
        let mut c = db::connection(pool).await?;
        let rows = sql_query(
            "SELECT (SELECT count(*) FROM mymedia.catalog_content WHERE item_id=c.id) AS total,
             t.item_id,t.position,t.title,t.section AS \"group\",t.line,t.start_ms AS \"startMs\"
          FROM mymedia.catalog_item c LEFT JOIN mymedia.catalog_content t
            ON t.item_id=c.id AND t.position>$3 AND t.position<=$3+100
          WHERE c.id=$1::uuid AND c.library_id=$2::uuid AND NOT c.removed ORDER BY t.position",
        )
        .bind::<Text, _>(&r.contents_id)
        .bind::<Text, _>(&r.library_id)
        .bind::<Integer, _>(r.offset.min(20_000) as i32)
        .load::<ValueRow>(&mut *c)
        .await
        .map_err(offline)?;
        let first = rows.first().ok_or_else(|| invalid("条目不存在"))?;
        let mut response = CatalogResponse {
            total: first.data["total"].as_u64().unwrap_or_default() as u32,
            ..Default::default()
        };
        let rows = db::catalog::properties_for(&mut c, "content_property", rows)
            .await
            .map_err(offline)?;
        for row in rows {
            if !row.data["position"].is_null() {
                response
                    .contents
                    .push(serde_json::from_value(row.content()).map_err(offline)?);
            }
        }
        return Ok(response);
    }
    let window = !r.episode_anchor.is_empty();
    let order = if window {
        if !r.episode_index
            || !r.display_only
            || !r.include_progress
            || !r.after.is_empty()
            || !r.skip_stats
            || !r.criteria.is_empty()
            || !r.filter.is_empty()
            || (!query.is_empty() && query != r.exact_series)
        {
            return Err(invalid("请指定分集导航条件"));
        }
        order::episode_window(&r.episode_anchor, &r.episode_work)?
    } else {
        order::Order::parse(&r, work_wall)?
    };
    let ranked_after = r.after.strip_prefix("rank:");
    let candidates = if by_ids {
        Some(r.item_ids.iter().map(|v| v.to_ascii_lowercase()).collect())
    } else if r.exact_series.is_empty()
        && (series_view || r.after.is_empty() || ranked_after.is_some() || !r.sort.is_empty())
    {
        search.candidates(pool, &r.library_id, r.query.trim()).await
    } else {
        None
    };
    if let Some(last) = ranked_after
        && r.sort.is_empty()
    {
        let ids = candidates
            .as_ref()
            .ok_or_else(|| invalid("搜索结果已变化，请重新查询"))?;
        if !ids.iter().any(|id| id == last) {
            return Err(invalid("搜索结果已变化，请重新查询"));
        }
    }
    let literal_search =
        candidates.is_none() && !r.query.trim().is_empty() && r.exact_series.is_empty();
    let ranked = candidates.is_some() && r.sort.is_empty();
    let mut c = db::connection(pool).await?;
    if series_view && query.is_empty() && r.filter.is_empty() && rules.is_empty() {
        return cards::list(&mut c, &r.library_id, &r.after).await;
    }
    if series_view {
        // Match the reconciled inventory before pagination, including series aliases.
        let gaps = if let Some(index) = r.criteria.iter().position(|f| f.key == "gaps") {
            let include = r.criteria.remove(index).value.trim() == "yes";
            let Some(filter) = inventory::missing(&mut c, &r.library_id, include).await? else {
                return Ok(CatalogResponse {
                    literal_search,
                    ..Default::default()
                });
            };
            Some(filter)
        } else {
            None
        };
        let rules = criteria(&r)?;
        let works = gaps
            .as_ref()
            .and_then(|g| g["works"].as_array())
            .map_or(&[][..], Vec::as_slice);
        let offset = 10 + rules.len() * 2;
        let gaps_sql = format!(
            "VALUES (${}::text, ${}::text, ${}::text)",
            offset + 1,
            offset + 2,
            offset + 3
        );
        let statement = db::projection::render(&order::series_sql())
            .replace("VALUES ($11::text, $12::text, $13::text)", &gaps_sql);
        let statement = db::values(&statement, 10, &["text", "text"], rules.len());
        let mut query_sql = sql_query(db::values(
            &statement,
            offset,
            &["text", "text", "text"],
            works.len(),
        ))
        .bind::<Text, _>(&r.library_id)
        .bind::<Text, _>(&r.after)
        .bind::<Text, _>(query)
        .bind::<Text, _>(&r.filter)
        .bind::<Text, _>(&r.exact_series)
        .bind::<Text, _>(&r.sort)
        .bind::<Nullable<Array<Text>>, _>(candidates)
        .bind::<Text, _>(&r.search_group)
        .bind::<Text, _>(crate::library::search::folded_query(query))
        .bind::<Nullable<Bool>, _>(gaps.as_ref().and_then(|g| g["include"].as_bool()))
        .into_boxed::<Pg>();
        for (key, value) in rules {
            query_sql = query_sql.bind::<Text, _>(key).bind::<Text, _>(value);
        }
        for work in works {
            for key in ["series", "year", "episodes"] {
                query_sql = query_sql.bind::<Text, _>(work[key].as_str().unwrap_or_default());
            }
        }
        let rows = query_sql.load::<ValueRow>(&mut *c).await.map_err(offline)?;
        let mut response = CatalogResponse {
            literal_search,
            ..Default::default()
        };
        for row in rows {
            let v = row.data;
            response.total = v["total"].as_u64().unwrap_or_default() as u32;
            response.pending = v["pending_total"].as_u64().unwrap_or_default() as u32;
            if v["id"].is_null() {
                continue;
            }
            if response.items.len() == 50 {
                response.next = response.items[49].work_key.clone();
                break;
            }
            let text = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
            response.items.push(CatalogItem {
                id: text("id"),
                work_key: text("identity"),
                series: text("name"),
                title: text("title"),
                thumbnail: text("thumbnail"),
                fields: [
                    "year", "episodes", "files", "seasons", "missing", "issues", "pending",
                ]
                .into_iter()
                .map(|key| FieldValue {
                    key: key.into(),
                    value: text(key),
                    ..Default::default()
                })
                .collect(),
                ..Default::default()
            });
        }
        return Ok(response);
    }
    let stats_sql = if r.all_libraries || by_ids {
        "SELECT $1::text AS provider,0 AS total,0 AS pending"
    } else if r.skip_stats {
        "SELECT provider,0 AS total,0 AS pending FROM mymedia.library WHERE id=$1::uuid"
    } else {
        "SELECT l.provider,count(c.id)::int AS total,
          count(c.id) FILTER(WHERE c.refresh_at<=now() AND c.missing_since IS NULL)::int AS pending
         FROM mymedia.library l LEFT JOIN mymedia.catalog_item c ON c.library_id=l.id AND NOT c.removed
         WHERE l.id=$1::uuid GROUP BY l.id"
    };
    let stats = sql_query(stats_sql)
        .bind::<Text, _>(&r.library_id)
        .get_result::<Stats>(&mut *c)
        .await
        .map_err(|_| invalid("请选择媒体库"))?;
    let gaps = gap_keys(&mut c, &r.library_id, &rules).await?;
    let mut query_sql = sql_query(filtered_query(&order.sql, 10, rules.len(), gaps.is_some()))
        .bind::<Text, _>(&r.library_id)
        .bind::<Text, _>(if ranked {
            ranked_after.unwrap_or("")
        } else {
            order.after
        })
        .bind::<Text, _>(r.query.trim())
        .bind::<Text, _>(&r.filter)
        .bind::<Text, _>(&r.exact_series)
        .bind::<Text, _>(&order.key)
        .bind::<Nullable<Array<Text>>, _>(candidates)
        .bind::<Text, _>(&r.search_group)
        .bind::<Text, _>(crate::library::search::folded_query(query))
        .bind::<diesel::sql_types::Bool, _>(r.include_progress)
        .into_boxed::<Pg>();
    for (key, value) in rules {
        query_sql = query_sql.bind::<Text, _>(key).bind::<Text, _>(value);
    }
    if let Some(keys) = gaps {
        query_sql = query_sql.bind::<Array<Text>, _>(keys);
    }
    let rows = c
        .build_transaction()
        .repeatable_read()
        .read_only()
        .run::<_, diesel::result::Error, _>(async |conn| {
            let mut rows = query_sql.load::<ValueRow>(conn).await?;
            if r.display_only && !by_ids {
                db::catalog::load_fields(
                    conn,
                    &mut rows,
                    Some(|key| visible_field(key, false, true)),
                )
                .await?;
            } else {
                db::catalog::load(conn, &mut rows).await?;
                actress_credits(conn, &mut rows).await?;
            }
            Ok(rows)
        })
        .await
        .map_err(offline)?;
    if window {
        let mut response = CatalogResponse {
            provider: stats.provider,
            ..Default::default()
        };
        for row in rows {
            let v = row.data;
            response.episode_recent = v["episodeRecent"].as_str().unwrap_or_default().into();
            response.episode_previous = v["episodePrevious"].as_str().unwrap_or_default().into();
            response.episode_following = v["episodeFollowing"].as_str().unwrap_or_default().into();
            if !v["firstId"].is_null()
                && response
                    .episode_seasons
                    .last()
                    .is_none_or(|s| s.first_id != v["firstId"])
            {
                response.episode_seasons.push(serde_json::from_value(json!({"season":v["season_name"],"firstId":v["firstId"],"count":v["count"],"watched":v["watched"]})).map_err(offline)?);
            }
            if !v["id"].is_null() {
                response
                    .items
                    .push(catalog_item(v, r.episode_index, r.display_only && !by_ids)?);
            }
        }
        return Ok(response);
    }
    let limit = if r.episode_index { 500 } else { 50 };
    let more = rows.len() > limit;
    let items = rows
        .into_iter()
        .take(limit)
        .map(|row| catalog_item(row.data, r.episode_index, r.display_only && !by_ids))
        .collect::<Result<Vec<_>>>()?;
    let next = if more {
        let last = items.last().unwrap();
        if ranked {
            format!("rank:{}", last.id)
        } else if order.custom {
            format!("{}:{}", order.key, last.id)
        } else if r.sort.is_empty() {
            last.id.clone()
        } else {
            last.path.clone()
        }
    } else {
        String::new()
    };
    Ok(CatalogResponse {
        literal_search,
        provider: stats.provider,
        total: stats.total as u32,
        pending: stats.pending as u32,
        items,
        next,
        ..Default::default()
    })
}
