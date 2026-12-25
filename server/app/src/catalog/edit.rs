use super::FIELDS;
use crate::db::{Result, invalid, offline};
use crate::mymedia::v1::{ChangeItemsRequest, ChangeItemsResponse};
use crate::{db, providers};
use diesel::sql_query;
use diesel::sql_types::{Array, Text};
use diesel_async::AsyncConnection;
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};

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
    if !r.refresh_identities.is_empty()
        && (!matches!(r.action.as_str(), "refresh" | "recheck")
            || !r.fields.is_empty()
            || !r.unlock.is_empty()
            || !r.provider.is_empty()
            || !r.external_id.is_empty()
            || r.refresh_identities.len() != r.ids.len()
            || r.refresh_identities
                .iter()
                .any(|v| v.path.is_empty() || v.work_key.is_empty()))
    {
        return Err(invalid("仅纯刷新或重新检查可携带完整的条目身份"));
    }
    if r.action == "match" {
        providers::provider(&r.provider)?;
        if r.provider == "local" || !providers::valid_id(&r.provider, &r.external_id) {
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
                    && (value.starts_with('0') || !providers::valid_id("bangumi", value)) =>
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
    let identities = &r.refresh_identities;
    let n = c
        .transaction::<_, diesel::result::Error, _>(async |conn| {
            let n = sql_query(include_str!("edit.sql"))
                .bind::<Text, _>(&r.library_id)
                .bind::<Array<Text>, _>(&r.ids)
                .bind::<Array<Text>, _>(&r.revisions)
                .bind::<Text, _>(&r.scope)
                .bind::<Text, _>(&r.action)
                .bind::<Text, _>(&r.provider)
                .bind::<Text, _>(&r.external_id)
                .bind::<Text, _>(patch.to_string())
                .bind::<Array<Text>, _>(&r.unlock)
                .bind::<Array<Text>, _>(identities.iter().map(|i| &i.path).collect::<Vec<_>>())
                .bind::<Array<Text>, _>(identities.iter().map(|i| &i.work_key).collect::<Vec<_>>())
                .bind::<Array<Text>, _>(identities.iter().map(|i| &i.season).collect::<Vec<_>>())
                .bind::<Array<Text>, _>(identities.iter().map(|i| &i.episode).collect::<Vec<_>>())
                .execute(conn)
                .await?;
            if n < r.ids.len() {
                return Err(diesel::result::Error::RollbackTransaction);
            }
            if r.action == "recheck" {
                sql_query("UPDATE mymedia.library SET dirty_at=now() WHERE id=$1::uuid")
                    .bind::<Text, _>(&r.library_id)
                    .execute(conn)
                    .await?;
            }
            Ok(n)
        })
        .await
        .map_err(|_| invalid("条目已变化或不适用，整批未提交，请刷新后再试"))?;
    Ok(ChangeItemsResponse {
        affected: n as u32,
        ..Default::default()
    })
}
