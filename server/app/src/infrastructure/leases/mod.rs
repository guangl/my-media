//! Shared lease checks for maintenance workers. No scheduling or queue dispatch here.
use crate::{
    infrastructure::db::{self, Result, TextRow, invalid, offline},
    infrastructure::resources,
};
use diesel::{
    sql_query,
    sql_types::{Bool, Double, Text},
};
use diesel_async::RunQueryDsl;

pub(crate) fn table(kind: &str) -> Result<&'static str> {
    match kind {
        "deep" => Ok("deep_check"),
        "segment" => Ok("segment_analysis"),
        "subtitle" => Ok("subtitle_job"),
        _ => Err(invalid("该任务需通过文件计划确认")),
    }
}

// A revoked lease prevents late heartbeat and completion writes. In playback
// mode, retain at most one running job per class when idle-only is disabled.
pub(crate) async fn heartbeat(
    pool: &db::Db,
    kind: &str,
    lease: &str,
    progress: f64,
) -> Result<Option<bool>> {
    let name = table(kind)?;
    let affected = if kind == "segment" {
        "c.id IN (j.item_id,j.peer_id)"
    } else {
        "c.id=j.item_id"
    };
    let sql=format!("UPDATE mymedia.{name} j SET updated=now(),progress=$2
        FROM mymedia.work_limit w WHERE j.lease=$1::uuid AND j.status='running' AND w.kind=$3
        RETURNING CASE WHEN EXISTS (SELECT FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
            WHERE {affected} AND NOT c.removed AND c.root=ANY(l.unavailable))
        OR ($4 AND (w.idle OR j.item_id<>(SELECT item_id FROM mymedia.{name}
        WHERE status='running' AND updated>=now()-interval '1 minute' ORDER BY started,item_id LIMIT 1)))
        THEN 'yield' ELSE 'continue' END data");
    let rows = sql_query(sql)
        .bind::<Text, _>(lease)
        .bind::<Double, _>(progress)
        .bind::<Text, _>(kind)
        .bind::<Bool, _>(resources::playback_active())
        .load::<TextRow>(&mut *db::connection(pool).await?)
        .await
        .map_err(offline)?;
    Ok(rows.into_iter().next().map(|row| row.data == "continue"))
}
