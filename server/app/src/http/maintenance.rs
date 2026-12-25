use crate::{db, db::TextRow, system::System};
use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

type Response = Result<Json<Value>, (StatusCode, String)>;
#[derive(Deserialize, Default)]
pub(super) struct Page {
    #[serde(default)]
    offset: u32,
    #[serde(default)]
    issue: String,
}
pub(super) async fn read(State(s): State<Arc<System>>, Query(page): Query<Page>) -> Response {
    let mut conn = s.database.conn().await.map_err(error)?;
    let data = sql_query(include_str!("maintenance.sql"))
        .bind::<Text, _>(page.offset.to_string())
        .bind::<Text, _>(page.issue)
        .get_result::<TextRow>(&mut conn)
        .await
        .map_err(|_| error(db::offline(())))?;
    serde_json::from_str(&data.data)
        .map(Json)
        .map_err(|_| error(db::offline(())))
}
fn error(e: connectrpc::ConnectError) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, e.to_string())
}
pub(super) async fn write(State(s): State<Arc<System>>, Json(input): Json<Value>) -> Response {
    let sql=match input["action"].as_str(){
 Some("sync") if std::env::var("MYMEDIA_ANIME_SYNC").as_deref()!=Ok("0")=>"UPDATE mymedia.maintenance SET sync_due=now() WHERE $1::json IS NOT NULL",
 Some("ratings") if std::env::var("MYMEDIA_IMDB_SYNC").as_deref()!=Ok("0")=>"UPDATE mymedia.maintenance SET ratings_due=now() WHERE $1::json IS NOT NULL AND EXISTS(SELECT FROM mymedia.catalog WHERE NOT removed AND root NOT LIKE '%/.private-video' AND fields->>'imdb' ~ '^tt[0-9]+$')",
 Some("ordered") if input["enabled"].is_boolean()=>"UPDATE mymedia.maintenance SET ordered=($1::json->>'enabled')::bool",
 Some("retry")=>"UPDATE mymedia.notice SET due=now(),attempts=0,status='等待' WHERE id=($1::json->>'id')::bigint AND status='发送失败'",
 Some("rule")=>"INSERT INTO mymedia.organize_rule(library_id,source,target,action)
 SELECT id,j->>'source',j->>'target',j->>'mode' FROM mymedia.library, (SELECT $1::json j) args
 WHERE id=(j->>'id')::uuid AND NOT retired AND kind IN ('movie','series','anime','documentary')
 AND j->>'source'=ANY(roots) AND j->>'target'=ANY(roots) AND NOT EXISTS(SELECT FROM unnest(roots) root WHERE root LIKE '%/.private-video')
 ON CONFLICT(library_id) DO UPDATE SET source=excluded.source,target=excluded.target,action=excluded.action,since=now()",
 Some("disable")=>"DELETE FROM mymedia.organize_rule WHERE library_id=($1::json->>'id')::uuid",
 Some("refresh")|Some("identify")=>"WITH selected AS (
 SELECT c.id,c.fingerprint,c.library_id,l.language,j FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id,
 (SELECT $1::json j) args WHERE c.id=(j->>'id')::uuid AND c.revision=(j->>'revision')::bigint AND NOT c.removed AND NOT c.held
 AND NOT l.retired AND l.kind IN ('anime','series') AND c.refresh_hold IS NULL AND c.claim IS NULL AND c.missing_since IS NULL
 AND c.fields->>'_automatic'='true' AND cardinality(c.locked)=0 AND coalesce(c.fields->>'groupId','')=''
 AND (j->>'action'='refresh' OR EXISTS(SELECT FROM mymedia.anime_episode e WHERE e.bangumi_episode=(j->>'bid')::integer
 AND jsonb_array_length(targets)=1 AND targets->0->>'type'='tv' AND targets->0->>'id'=coalesce(CASE WHEN c.provider='tmdb' THEN nullif(c.external_id,'') END,substring(c.path from '(?i)\\[tmdbid=([0-9]+)\\]'),c.fields->>'_tmdbHint'))) FOR UPDATE OF c),
 mapped AS (INSERT INTO mymedia.anime_identification(item_id,fingerprint,bangumi_episode,air)
 SELECT id,fingerprint,(j->>'bid')::int,coalesce(nullif(j->>'air','')::date,(
   SELECT (ep->>'air')::date FROM mymedia.anime_episode e
   JOIN mymedia.guide g ON g.provider='tmdb' AND g.mapping='' AND g.language=selected.language
     AND g.external_id=e.targets->0->>'id'
   CROSS JOIN LATERAL jsonb_array_elements(g.entries) ep
   WHERE e.bangumi_episode=(j->>'bid')::int AND ep->>'season'=e.targets->0->>'season'
     AND ep->>'episode'=e.targets->0->>'episode'
 )) FROM selected WHERE j->>'action'='identify'
 ON CONFLICT(item_id) DO UPDATE SET fingerprint=excluded.fingerprint,bangumi_episode=excluded.bangumi_episode,air=excluded.air,verified_target=NULL)
 UPDATE mymedia.catalog c SET refresh_at=now(),force_refresh=true,revision=revision+1 FROM selected WHERE c.id=selected.id",
 _=>return Err(error(db::invalid("操作不可用或同步已关闭")))
 };
    let n = sql_query(sql)
        .bind::<Text, _>(input.to_string())
        .execute(&mut s.database.conn().await.map_err(error)?)
        .await
        .map_err(|_| {
            error(db::invalid(if input["action"] == "identify" {
                "无法核实目标分集，请检查分集编号并重新采集"
            } else {
                "请检查编号和根目录"
            }))
        })?;
    if n == 0 {
        return Err(error(db::invalid(
            "记录不可用、已锁定或已变化，请刷新后重试",
        )));
    }
    Ok(Json(Value::Bool(true)))
}
