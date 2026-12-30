use super::Result;
use crate::infrastructure::db::{self, TextRow};
use diesel::sql_query;
use diesel_async::{AsyncConnection, RunQueryDsl};
use metadata_providers::transfer::Query;
use serde_json::json;

pub(super) async fn refresh(pool: &db::Db) -> Result<()> {
    let ids=sql_query(crate::infrastructure::db::projection::render("SELECT DISTINCT x.external_id data FROM mymedia.catalog_identifier x JOIN mymedia.catalog_item c ON c.id=x.item_id WHERE NOT c.removed AND x.provider=@{ratings} AND x.external_id ~ @{rating_id}"))
 .load::<TextRow>(&mut *db::connection(pool).await.map_err(|_|"pool")?).await.map_err(|_|"catalog")?.into_iter().map(|row|row.data).collect();
    let data: Vec<serde_json::Value> = crate::metadata::endpoint()
        .map_err(|_| "元数据服务不可用")?
        .transfer(Query::Ratings(ids))
        .await?;
    let rows = data
        .iter()
        .map(|v| json!([v["id"], v["score"], v["votes"]]))
        .collect::<Vec<_>>();
    db::connection(pool).await.map_err(|_|"pool")?.transaction::<_,diesel::result::Error,_>(async |c|{
        db::execute_batches(c,&db::projection::render("WITH ratings(id,score,votes) AS (VALUES ($1::text, $2::text, $3::text)), changed AS (
        UPDATE mymedia.catalog_item c SET revision=revision+1,changed_at=now()
        FROM ratings r JOIN mymedia.catalog_identifier x ON x.provider=@{ratings} AND x.external_id=r.id
        LEFT JOIN mymedia.catalog_rating old ON old.item_id=x.item_id AND old.provider=@{ratings}
        WHERE NOT removed AND NOT held AND claim IS NULL AND c.id=x.item_id
        AND NOT locked && ARRAY[@{rating_locks}] AND (old.score IS DISTINCT FROM r.score OR old.votes IS DISTINCT FROM r.votes)
        RETURNING c.id,r.score,r.votes)
        INSERT INTO mymedia.catalog_rating SELECT id,@{ratings},score,votes FROM changed
        ON CONFLICT(item_id,provider) DO UPDATE SET score=excluded.score,votes=excluded.votes"),
        &["text","text","text"],&rows).await
    }).await.map_err(|_|"IMDb 写入失败")?;
    Ok(())
}
