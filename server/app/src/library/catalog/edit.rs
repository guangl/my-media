use super::FIELDS;
use crate::infrastructure::db::{Result, invalid, offline};
use crate::library::actresses;
use crate::mymedia::v1::{ChangeItemsRequest, ChangeItemsResponse};
use crate::{infrastructure::db, library::providers};
use diesel::sql_query;
use diesel::sql_types::Text;
use diesel_async::AsyncConnection;
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};

#[cfg(test)]
#[path = "../../../../tests/app/library/catalog/edit/tests.rs"]
mod tests;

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
        metadata_providers::matching::validate_edit(&f.key, value).map_err(invalid)?;
        v[&f.key] = json!(value);
    }
    Ok(v)
}

pub async fn change(pool: &db::Db, r: ChangeItemsRequest) -> Result<ChangeItemsResponse> {
    let patch = validate(&r)?;
    let mut c = db::connection(pool).await?;
    // A review applies to this file only. Replacing the file replaces media_info.
    let review = subtitle_core::eligibility::manual_review(&r.action);
    if !review.is_empty() {
        if r.ids.len() != 1 || !r.fields.is_empty() || !r.unlock.is_empty() {
            return Err(invalid("请逐个核实字幕"));
        }
        let affected = sql_query(db::subtitle_filters::render(
            "UPDATE mymedia.catalog_item c SET revision=revision+1,claim=NULL,claimed_until=NULL,
            probe_caption_review=nullif($4,'reset')
            FROM mymedia.library l WHERE l.id=c.library_id AND c.library_id=$1::uuid
            AND c.id=$2::uuid AND c.revision=$3::bigint AND NOT c.removed
            AND c.problem='' AND c.missing_since IS NULL AND c.probe_present
            AND {{manual_review}}",
        ))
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
    let write = metadata_core::catalog::Edit::new(&r.action);
    let n = c
        .transaction::<_, diesel::result::Error, _>(async |conn| {
            let selection=r.ids.iter().enumerate().map(|(i,id)|{
                let identity=identities.get(i);
                json!([id,r.revisions[i],identity.map(|v|&v.path),identity.map(|v|&v.work_key),identity.map(|v|&v.season),identity.map(|v|&v.episode)])
            }).collect::<Vec<_>>();
            let mut rows=db::batch(include_str!("edit.sql"),&[json!(r.library_id),json!(r.scope),json!(r.action)],
                &["uuid","bigint","text","text","text","text"],&selection)?.load::<db::ValueRow>(conn).await?;
            db::catalog::load(conn,&mut rows).await?;
            let n=rows.len();
            let mut updates=Vec::with_capacity(n);
            let mut changes=Vec::new();
            for row in rows {
                let (update,fields)=edit_row(&row.data,&r,&patch);
                updates.push(update);
                if row.data["fields"]!=fields{changes.push((row.data["id"].clone(),fields));}
            }
            db::catalog::store(conn,&changes).await?;
            for part in updates.chunks(500){
                let changed=db::batch("UPDATE mymedia.catalog_item c SET
                  revision=revision+1,claim=NULL,claimed_until=NULL,note='',
                  locked=v.locks,
                  series=coalesce($4,series),season=coalesce($5,season),episode=coalesce($6,episode),
                  provider=CASE WHEN $1::bool THEN $2 ELSE provider END,
                  external_id=CASE WHEN $1::bool THEN $3 ELSE external_id END,
                  force_refresh=$7::bool,removed=$8::bool,
                  fingerprint=CASE WHEN $9::bool AND fingerprint NOT LIKE '%:kind'
                    THEN split_part(fingerprint,':',1)||':recheck' ELSE fingerprint END,
                  refresh_at=CASE WHEN library_id IN (SELECT id FROM mymedia.library WHERE kind=ANY($10::text[]))
                    OR $11::bool THEN NULL WHEN problem='' THEN now() ELSE refresh_at END
                  FROM (VALUES ($12::uuid, $13::text[])) v(id,locks)
                  WHERE c.id=v.id",
                  &[json!(write.assign),json!(r.provider),json!(r.external_id),patch["series"].clone(),patch["season"].clone(),patch["episode"].clone(),json!(write.force),json!(write.remove),json!(write.recheck),json!(metadata_core::catalog::LOCAL),json!(write.clear)],
                  &["uuid","text[]"],part)?.execute(conn).await?;
                if changed!=part.len(){return Err(diesel::result::Error::RollbackTransaction);}
            }
            if !changes.is_empty() || write.remove || write.assign {
                let items=updates.iter().filter_map(|v|v[0].as_str()).collect::<Vec<_>>();
                actresses::relink(conn,&items,&Value::Null).await?;
            }
            if n < r.ids.len() {
                return Err(diesel::result::Error::RollbackTransaction);
            }
            if write.recheck {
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

fn edit_row(row: &Value, request: &ChangeItemsRequest, patch: &Value) -> (Value, Value) {
    metadata_providers::matching::edit_row(
        row,
        &request.action,
        &request.provider,
        &request.external_id,
        &request.unlock,
        patch,
    )
}
