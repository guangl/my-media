use super::{cards, inventory, order};
use crate::db;
use crate::db::{Result, TextRow, invalid, offline};
use crate::mymedia::v1::{CatalogItem, CatalogRequest, CatalogResponse};
use diesel::sql_types::{Array, Integer, Nullable, Text};
use diesel::{QueryableByName, sql_query};
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};

#[derive(QueryableByName)]
struct Stats {
    #[diesel(sql_type=Text)]
    provider: String,
    #[diesel(sql_type=Integer)]
    total: i32,
    #[diesel(sql_type=Integer)]
    pending: i32,
}

fn criteria(r: &CatalogRequest) -> Result<String> {
    let mut rules = serde_json::Map::new();
    for field in &r.criteria {
        let v = field.value.trim();
        let valid = match field.key.as_str() {
            "workKey" => v.starts_with(&format!("{}/", r.library_id)) && !r.library_id.is_empty(),
            "season" => v.parse::<u16>().is_ok(),
            "year" => v.len() == 4 && v.bytes().all(|b| b.is_ascii_digit()),
            "decade" => v.len() == 4 && v.ends_with('0') && v.bytes().all(|b| b.is_ascii_digit()),
            "ratingSource" => matches!(v, "bangumi" | "tmdb" | "imdb"),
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
    Ok(Value::Object(rules).to_string())
}

pub(crate) async fn filters(
    pool: &db::Db,
    search: &crate::search::Search,
    request: CatalogRequest,
) -> Result<Vec<Value>> {
    if !crate::db::uuid(&request.library_id) {
        return Err(invalid("请选择媒体库"));
    }
    let rules = criteria(&request)?;
    let query = request.query.trim();
    let candidates = search.candidates(pool, &request.library_id, query).await;
    sql_query(order::filter_sql())
        .bind::<Text, _>(&request.library_id)
        .bind::<Nullable<Array<Text>>, _>(candidates)
        .bind::<Text, _>(query)
        .bind::<Text, _>(rules)
        .load::<TextRow>(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?
        .into_iter()
        .map(|row| serde_json::from_str(&row.data).map_err(offline))
        .collect()
}

pub async fn list(
    pool: &db::Db,
    search: &crate::search::Search,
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
            || r.item_ids.iter().any(|id| !crate::db::uuid(id))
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
        let item=sql_query("SELECT jsonb_build_object('total',jsonb_array_length(contents),
          'contents',COALESCE((SELECT jsonb_agg(contents->i ORDER BY i) FROM generate_series($3,LEAST($3+99,jsonb_array_length(contents)-1)) i),'[]'))::text AS data
          FROM mymedia.catalog WHERE id=$1::uuid AND library_id=$2::uuid AND NOT removed")
          .bind::<Text,_>(&r.contents_id).bind::<Text,_>(&r.library_id).bind::<Integer,_>(r.offset.min(20_000) as i32)
          .get_result::<TextRow>(&mut c).await.map_err(|_|invalid("条目不存在"))?;
        return serde_json::from_str(&item.data).map_err(offline);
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
        order::Order::parse(&r.sort, &r.after)?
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
    if series_view && query.is_empty() && r.filter.is_empty() && rules == "{}" {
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
        let row = sql_query(order::series_sql())
            .bind::<Text, _>(&r.library_id)
            .bind::<Text, _>(&r.after)
            .bind::<Text, _>(query)
            .bind::<Text, _>(&r.filter)
            .bind::<Text, _>(&r.exact_series)
            .bind::<Text, _>(&r.sort)
            .bind::<Nullable<Array<Text>>, _>(candidates)
            .bind::<Text, _>(&r.search_group)
            .bind::<Text, _>(crate::search::folded_query(query))
            .bind::<Text, _>(rules)
            .bind::<Nullable<Text>, _>(gaps)
            .get_result::<TextRow>(&mut c)
            .await
            .map_err(offline)?;
        let mut response: CatalogResponse = serde_json::from_str(&row.data).map_err(offline)?;
        response.literal_search = literal_search;
        return Ok(response);
    }
    let stats_sql = if r.all_libraries || by_ids {
        "SELECT $1::text AS provider,0 AS total,0 AS pending"
    } else if r.skip_stats {
        "SELECT provider,0 AS total,0 AS pending FROM mymedia.library WHERE id=$1::uuid"
    } else {
        "SELECT l.provider,count(c.id)::int AS total,
          count(c.id) FILTER(WHERE c.refresh_at<=now() AND c.missing_since IS NULL)::int AS pending
         FROM mymedia.library l LEFT JOIN mymedia.catalog c ON c.library_id=l.id AND NOT c.removed
         WHERE l.id=$1::uuid GROUP BY l.id"
    };
    let stats = sql_query(stats_sql)
        .bind::<Text, _>(&r.library_id)
        .get_result::<Stats>(&mut c)
        .await
        .map_err(|_| invalid("请选择媒体库"))?;
    let rows = sql_query(order.sql.as_ref())
        .bind::<Text, _>(&r.library_id)
        .bind::<Text, _>(if ranked {
            ranked_after.unwrap_or("")
        } else {
            order.after
        })
        .bind::<Text, _>(r.query.trim())
        .bind::<Text, _>(r.filter)
        .bind::<Text, _>(r.exact_series)
        .bind::<Text, _>(&order.key)
        .bind::<Nullable<Array<Text>>, _>(candidates)
        .bind::<Text, _>(&r.search_group)
        .bind::<Text, _>(crate::search::folded_query(query))
        .bind::<Text, _>(rules)
        .bind::<diesel::sql_types::Bool, _>(r.include_progress)
        .bind::<diesel::sql_types::Bool, _>(r.episode_index)
        .bind::<diesel::sql_types::Bool, _>(r.display_only && !by_ids)
        .load::<TextRow>(&mut c)
        .await
        .map_err(offline)?;
    if window {
        let row = rows.first().ok_or_else(|| invalid("选集加载失败"))?;
        let mut response: CatalogResponse = serde_json::from_str(&row.data).map_err(offline)?;
        response.provider = stats.provider;
        return Ok(response);
    }
    let limit = if r.episode_index { 500 } else { 50 };
    let more = rows.len() > limit;
    let items = rows
        .iter()
        .take(limit)
        .map(|row| serde_json::from_str::<CatalogItem>(&row.data).map_err(offline))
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
