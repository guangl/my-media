use super::{CAST_FIELDS, Target, string};
use crate::infrastructure::db::ValueRow;
use crate::infrastructure::db::{self, Db, Result, invalid};
use crate::library::actresses;
use diesel::{result::Error, sql_query, sql_types::Text};
use diesel_async::{AsyncConnection, RunQueryDsl};
use metadata_providers::av::credits::actress_sources;
use serde_json::{Value, json};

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
        "SELECT r.*,h.work_id FROM mymedia.harvest h JOIN mymedia.harvest_record r ON r.job_id=h.id
        WHERE h.id=$1::uuid AND library=$2::uuid AND h.status='done' FOR UPDATE OF h",
    )
    .bind::<Text, _>(id)
    .bind::<Text, _>(library)
    .get_result::<ValueRow>(c)
    .await?;
    let record = super::records::read(c, data.data).await?;
    let targets: Vec<Target> = serde_json::from_value(
        match v.get("targets") {
            Some(items)=>items.clone(),
            None=>ValueRow::list(sql_query("SELECT item_id AS id, revision FROM mymedia.harvest_selection WHERE job_id=$1::uuid ORDER BY position").bind::<Text,_>(id).load(c).await?),
        },
    )
    .map_err(|_| Error::RollbackTransaction)?;
    if targets.is_empty() || targets.len() > 500 {
        return Err(Error::RollbackTransaction);
    }
    let selection = targets
        .iter()
        .map(|t| json!([t.id, t.revision]))
        .collect::<Vec<_>>();
    let mut rows = db::batch(
        "SELECT c.id,c.season,c.episode,c.provider,c.external_id,c.meta_group_id,
            l.language,l.refresh_days,c.meta_summary,c.locked
        FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
        JOIN (VALUES ($2::uuid, $3::bigint)) t(id,revision) ON c.id=t.id AND c.revision=t.revision
        WHERE c.library_id=$1::uuid AND NOT c.removed AND NOT l.retired
          AND l.kind IN ('movie','series','anime','documentary')
          AND NOT c.root=ANY(l.unavailable) AND c.missing_since IS NULL AND c.problem=''
        ORDER BY c.id FOR UPDATE OF c",
        &[json!(library)],
        &["uuid", "bigint"],
        &selection,
    )?
    .load::<ValueRow>(c)
    .await?;
    if rows.len() != targets.len()
        || rows
            .windows(2)
            .any(|pair| pair[0].data["id"] == pair[1].data["id"])
    {
        return Err(Error::RollbackTransaction);
    }
    db::catalog::load(c, &mut rows).await?;
    let mut changes = Vec::new();
    let mut updates = Vec::new();
    for row in rows {
        let item = row.data["id"].clone();
        let original = row.data["fields"].clone();
        let plan = metadata_providers::harvest::apply(
            &record,
            row.data,
            v["replace"] == true,
            &CAST_FIELDS,
        )
        .ok_or(Error::RollbackTransaction)?;
        updates.push(json!([
            item,
            plan.provider,
            plan.external,
            plan.refresh_days
        ]));
        if plan.fields != original {
            changes.push((item, plan.fields));
        }
    }
    db::catalog::store(c, &changes).await?;
    let written = db::batch(
        &db::projection::render(include_str!("write.sql")),
        &[],
        &["uuid", "text", "text", "integer"],
        &updates,
    )?
    .execute(c)
    .await?;
    if written != targets.len() {
        return Err(Error::RollbackTransaction);
    }
    let items = targets.iter().map(|t| t.id.as_str()).collect::<Vec<_>>();
    actresses::relink(c, &items, &actress_sources(&record).unwrap_or_default()).await?;
    sql_query("UPDATE mymedia.harvest SET applied=now() WHERE id=$1::uuid")
        .bind::<Text, _>(id)
        .execute(c)
        .await?;
    Ok(targets.len())
}
