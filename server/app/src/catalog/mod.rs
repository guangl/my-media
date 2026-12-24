use crate::db::{Result, invalid, offline};
use crate::mymedia::v1::{
    CatalogItem, CatalogRequest, CatalogResponse, ChangeItemsRequest, ChangeItemsResponse,
};
use crate::{db, metadata};
use diesel::sql_types::{Array, Integer, Nullable, Text};
use diesel::{QueryableByName, sql_query};
use diesel_async::AsyncConnection;
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};

mod cards;
pub mod changes;
pub(crate) mod collections;
pub(crate) mod inventory;
mod order;
pub(crate) mod versions;
pub(crate) mod watch_order;

pub const FIELDS: &[&str] = &[
    "title",
    "original",
    "aliases",
    "summary",
    "date",
    "rating",
    "votes",
    "country",
    "language",
    "genres",
    "tags",
    "companies",
    "movieSeries",
    "classification",
    "distributors",
    "gallery",
    "tmdbScore",
    "tmdbVotes",
    "bangumiScore",
    "bangumiVotes",
    "imdbScore",
    "imdbVotes",
    "actors",
    "directors",
    "voices",
    "characters",
    "seasonTitle",
    "seasonPoster",
    "landscape",
    "episodeAirDate",
    "episodeTitle",
    "episodeSummary",
    "poster",
    "backdrop",
    "logo",
    "still",
    "status",
    "ended",
    "season",
    "episode",
    "series",
    "mediaType",
    "groupId",
    "bangumiId",
    "imdb",
    "wikidata",
];
#[derive(QueryableByName)]
struct Item {
    #[diesel(sql_type=Text)]
    data: String,
}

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
    if !crate::shelf::uuid(&request.library_id) {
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
        .load::<Item>(&mut db::connection(pool).await?)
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
            || r.item_ids.iter().any(|id| !crate::shelf::uuid(id))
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
          .get_result::<Item>(&mut c).await.map_err(|_|invalid("条目不存在"))?;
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
            Some(inventory::missing(&mut c, &r.library_id, include).await?)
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
            .get_result::<Item>(&mut c)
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
        .load::<Item>(&mut c)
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

fn validate(r: &ChangeItemsRequest) -> Result<Value> {
    if r.ids.is_empty()
        || r.ids.len() > 100
        || r.ids.len() != r.revisions.len()
        || r.revisions.iter().any(|s| s.parse::<i64>().is_err())
    {
        return Err(invalid("请选择 1 到 100 个条目及对应版本"));
    }
    if !matches!(
        r.action.as_str(),
        "edit"
            | "match"
            | "refresh"
            | "confirm"
            | "recheck"
            | "captionHard"
            | "captionMissing"
            | "captionReset"
    ) || !matches!(r.scope.as_str(), "" | "item" | "season" | "series")
        || (matches!(r.scope.as_str(), "season" | "series")
            && (r.ids.len() != 1 || r.action != "refresh"))
    {
        return Err(invalid("操作范围无效"));
    }
    if r.action == "match" {
        metadata::provider(&r.provider)?;
        if r.provider == "local" || !metadata::valid_id(&r.provider, &r.external_id) {
            return Err(invalid("请填写有效的来源 ID"));
        }
    }
    let mut v = json!({});
    if r.fields.len() > FIELDS.len() || r.unlock.iter().any(|k| !FIELDS.contains(&k.as_str())) {
        return Err(invalid("未知字段"));
    }
    for f in &r.fields {
        let value = f.value.trim();
        if !FIELDS.contains(&f.key.as_str())
            || value.len() > 16384
            || value.contains('\0')
            || r.unlock.contains(&f.key)
        {
            return Err(invalid("请检查字段和锁定状态"));
        }
        match f.key.as_str() {
            "tmdbScore" | "imdbScore" | "bangumiScore"
                if !value.is_empty()
                    && !value.parse::<f64>().is_ok_and(|v| (0.0..=10.).contains(&v)) =>
            {
                return Err(invalid("评分应为 0 到 10"));
            }
            "tmdbVotes" | "imdbVotes" | "bangumiVotes"
                if !value.is_empty() && value.parse::<u64>().is_err() =>
            {
                return Err(invalid("评分人数应为非负整数"));
            }
            "bangumiId"
                if !value.is_empty()
                    && (value.starts_with('0') || !metadata::valid_id("bangumi", value)) =>
            {
                return Err(invalid("Bangumi ID 应为正整数"));
            }
            "season" | "episode" if !value.is_empty() && value.parse::<u16>().is_err() => {
                return Err(invalid("季集编号应为非负整数"));
            }
            "series" | "title" if value.is_empty() => return Err(invalid("名称不能为空")),
            "mediaType" if !matches!(value, "movie" | "tv") => return Err(invalid("来源类型无效")),
            "groupId"
                if !value
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-') =>
            {
                return Err(invalid("分集组 ID 无效"));
            }
            _ => {}
        }
        v[&f.key] = json!(value);
    }
    Ok(v)
}

pub async fn change(pool: &db::Db, r: ChangeItemsRequest) -> Result<ChangeItemsResponse> {
    let patch = validate(&r)?;
    let mut c = db::connection(pool).await?;
    // A review applies to this file only. Replacing the file replaces media_info.
    let review = match r.action.as_str() {
        "captionHard" => "hard",
        "captionMissing" => "missing",
        "captionReset" => "reset",
        _ => "",
    };
    if !review.is_empty() {
        if r.ids.len() != 1 || !r.fields.is_empty() || !r.unlock.is_empty() {
            return Err(invalid("请逐个核实字幕"));
        }
        let affected = sql_query(
            "UPDATE mymedia.catalog c SET revision=revision+1,claim=NULL,claimed_until=NULL,
            media_info=CASE WHEN $4='reset' THEN media_info-'captionReview'
              ELSE media_info||jsonb_build_object('captionReview',$4::text) END
            FROM mymedia.library l WHERE l.id=c.library_id AND c.library_id=$1::uuid
            AND c.id=$2::uuid AND c.revision=$3::bigint AND NOT c.removed
            AND l.kind NOT IN ('music','novel','comic') AND c.problem=''
            AND c.missing_since IS NULL AND c.media_info IS NOT NULL
            AND ($4='reset' OR (coalesce(media_info->>'chinese','')<>'yes'
              AND coalesce(media_info->>'sidecar','no')<>'yes'
              AND ($4<>'missing' OR coalesce(media_info->>'sidecar','no')='no')))",
        )
        .bind::<Text, _>(&r.library_id)
        .bind::<Text, _>(&r.ids[0])
        .bind::<Text, _>(&r.revisions[0])
        .bind::<Text, _>(review)
        .execute(&mut c)
        .await
        .map_err(offline)?;
        if affected == 0 {
            return Err(invalid("条目已变化或有字幕轨待核查，请刷新后再试"));
        }
        return Ok(ChangeItemsResponse {
            affected: 1,
            ..Default::default()
        });
    }
    let n=c.transaction::<_,diesel::result::Error,_>(async |conn|{
        let n=sql_query("WITH selected AS (
          SELECT c.* FROM mymedia.catalog c JOIN mymedia.library lib ON lib.id=c.library_id JOIN unnest($2::text[],$3::text[]) v(id,rev) ON c.id=v.id::uuid AND c.revision=v.rev::bigint
          WHERE c.library_id=$1::uuid AND NOT c.removed AND (lib.kind NOT IN ('music','novel','comic') OR $5 IN ('edit','confirm','recheck')) ORDER BY c.id FOR UPDATE OF c
        ), targets AS (
          SELECT c.id FROM mymedia.catalog c JOIN selected s ON
          (c.id=s.id OR ($4 IN ('series','season') AND c.series=s.series AND c.year=s.year AND ($4='series' OR c.season=s.season)))
          WHERE c.library_id=$1::uuid AND NOT c.removed
        ) UPDATE mymedia.catalog c SET
          revision=revision+1,claim=NULL,claimed_until=NULL,note='',
          fields=(CASE WHEN $5='match' AND (provider<>$6 OR external_id<>$7) THEN
             COALESCE((SELECT jsonb_object_agg(key,value) FROM jsonb_each(fields) WHERE key=ANY(locked)),'{}'::jsonb)
             ELSE fields END)||$8::jsonb,
          locked=ARRAY(SELECT DISTINCT k FROM unnest(locked||ARRAY(SELECT jsonb_object_keys($8::jsonb))) k WHERE k<>ALL($9::text[])),
          series=COALESCE($8::jsonb->>'series',series),season=COALESCE($8::jsonb->>'season',season),episode=COALESCE($8::jsonb->>'episode',episode),
          provider=CASE WHEN $5='match' THEN $6 ELSE provider END,
          external_id=CASE WHEN $5='match' THEN $7 ELSE external_id END,
          force_refresh=$5 IN ('match','refresh'),
          removed=$5='confirm',fingerprint=CASE WHEN $5='recheck' AND fingerprint NOT LIKE '%:kind'
            THEN split_part(fingerprint,':',1)||':recheck' ELSE fingerprint END,
          refresh_at=CASE WHEN library_id IN (SELECT id FROM mymedia.library WHERE kind IN ('music','novel','comic')) OR $5 IN ('confirm','recheck') THEN NULL WHEN problem='' THEN now() ELSE refresh_at END
        WHERE id IN (SELECT id FROM targets)
          AND ($5<>'confirm' OR (held AND missing_since IS NOT NULL))")
        .bind::<Text,_>(&r.library_id).bind::<Array<Text>,_>(&r.ids).bind::<Array<Text>,_>(&r.revisions)
        .bind::<Text,_>(&r.scope).bind::<Text,_>(&r.action).bind::<Text,_>(&r.provider).bind::<Text,_>(&r.external_id)
        .bind::<Text,_>(patch.to_string()).bind::<Array<Text>,_>(&r.unlock).execute(conn).await?;
        if n<r.ids.len(){return Err(diesel::result::Error::RollbackTransaction)}
        if r.action=="recheck"{
            sql_query("UPDATE mymedia.library SET dirty_at=now() WHERE id=$1::uuid").bind::<Text,_>(&r.library_id).execute(conn).await?;
        }
        Ok(n)
    }).await.map_err(|_|invalid("条目已变化或不适用，整批未提交，请刷新后再试"))?;
    Ok(ChangeItemsResponse {
        affected: n as u32,
        ..Default::default()
    })
}

/// Prioritize an already queued first import. Never schedule a refresh on a read.
pub(crate) async fn prioritize(c: &mut db::Conn, lib: &str, key: &str) -> Result<usize> {
    if !crate::shelf::uuid(lib) || !key.starts_with(&format!("{lib}/")) || key.len() > 128 {
        return Err(invalid("作品无效"));
    }
    sql_query(r"WITH pending AS (
        SELECT id FROM mymedia.catalog c WHERE library_id=$1::uuid AND NOT removed
        AND provider='auto' AND external_id='' AND refreshed_at IS NULL AND refresh_at<=now()
        AND refresh_hold IS NULL AND refresh_failures=0 AND refresh_priority=0 AND claim IS NULL AND problem=''
        AND missing_since IS NULL AND NOT held
        AND coalesce(library_id::text||'/tmdb-'||substring(path from '(?i)\[tmdbid=([0-9]+)\]'),
            mymedia.work_key(library_id,series,year,id))=$2
        ORDER BY season,episode,id LIMIT 50 FOR UPDATE SKIP LOCKED)
        UPDATE mymedia.catalog SET refresh_at=now()-interval '1 day' WHERE id IN (SELECT id FROM pending)")
    .bind::<Text,_>(lib).bind::<Text,_>(key).execute(c).await.map_err(offline)
}
