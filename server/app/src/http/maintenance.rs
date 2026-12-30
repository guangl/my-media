use crate::{
    infrastructure::{
        db::{self, ValueRow},
        services::metadata_configured,
    },
    system::System,
};
use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use diesel::{
    sql_query,
    sql_types::{Array, Integer, Text},
};
use diesel_async::RunQueryDsl;
use futures_util::TryStreamExt;
use metadata_providers::refresh::scan;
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
    let report=conn.build_transaction().read_only().repeatable_read().run::<_,diesel::result::Error,_>(async |c| {
        let mut summary=metadata_core::catalog::Quality::default();
        {
            let mut rows=sql_query(db::projection::render(include_str!("maintenance.sql"))).load_stream::<ValueRow>(c).await?;
            while let Some(row)=rows.try_next().await?{
                summary.push(row.data,&page.issue,page.offset as usize);
            }
        }
        let mut report=summary.finish(page.offset as usize);
        let quality=report["quality"].as_array_mut().unwrap();
        let ids=quality.iter().filter_map(|v|v["bangumi_episode"].as_i64().map(|n|n as i32)).collect::<Vec<_>>();
        let targets=sql_query("SELECT bangumi_episode,kind AS type,tmdb_id AS id,season,episode FROM mymedia.episode_target
            WHERE bangumi_episode=ANY($1) ORDER BY bangumi_episode,position").bind::<Array<Integer>,_>(ids).load::<ValueRow>(c).await?;
        for issue in quality {
            issue["targets"]=targets.iter().filter(|r|r.data["bangumi_episode"]==issue["bangumi_episode"]).map(|r|{
                let mut target=r.data.clone();
                target.as_object_mut().unwrap().retain(|k,v|k!="bangumi_episode" && !v.is_null());
                target
            }).collect();
        }
        report["settings"]=sql_query("SELECT * FROM mymedia.maintenance").get_result::<ValueRow>(c).await?.data;
        if let Some(row)=sql_query("SELECT * FROM mymedia.anime_mapping_release").load::<ValueRow>(c).await?.pop(){
            report["release"]=row.data;
        } else {report["release"]=Value::Null;}
        report["logs"]=ValueRow::all(c,"SELECT * FROM mymedia.sync_log ORDER BY id DESC LIMIT 12").await?;
        report["notices"]=ValueRow::all(c,"SELECT * FROM mymedia.notice ORDER BY id DESC LIMIT 50").await?;
        report["attempts"]=ValueRow::all(c,"SELECT series,season,episode,result,updated
            FROM mymedia.organize_attempt JOIN mymedia.catalog_item ON item_id=id ORDER BY updated DESC LIMIT 10").await?;
        let libraries=sql_query("SELECT l.id,l.name,l.roots,r.library_id,r.source,r.target,r.action,r.since
            FROM mymedia.library l LEFT JOIN mymedia.organize_rule r ON r.library_id=l.id
            WHERE NOT retired AND kind IN ('anime','series','movie','documentary') ORDER BY l.id")
            .load::<ValueRow>(c).await?;
        report["libraries"]=libraries.into_iter().map(|mut row|{
            let v=&mut row.data;
            let id=v["id"].take();
            let name=v["name"].take();
            let roots=v["roots"].take();
            let rule=if v["library_id"].is_null(){Value::Null}else{
                v.as_object_mut().unwrap().retain(|_,value|!value.is_null());
                v.take()
            };
            serde_json::json!({"id":id,"name":name,"roots":roots,"rule":rule})
        }).collect();
        Ok(report)
    }).await.map_err(|e|error(db::offline(e)))?;
    Ok(Json(report))
}
fn error(e: connectrpc::ConnectError) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, e.to_string())
}
pub(super) async fn write(State(s): State<Arc<System>>, Json(input): Json<Value>) -> Response {
    let action = input["action"].as_str().unwrap_or_default();
    if matches!(action, "sync" | "ratings") && !metadata_configured() {
        return Err(error(db::invalid("未配置元数据服务，无法调度同步")));
    }
    let sql=match input["action"].as_str(){
 Some("sync") if std::env::var("MYMEDIA_ANIME_SYNC").as_deref()!=Ok("0")=>"UPDATE mymedia.maintenance SET sync_due=now()",
 Some("ratings") if std::env::var("MYMEDIA_IMDB_SYNC").as_deref()!=Ok("0")=>"UPDATE mymedia.maintenance SET ratings_due=now() WHERE EXISTS(SELECT FROM mymedia.catalog_identifier x JOIN mymedia.catalog_item c ON c.id=x.item_id WHERE NOT c.removed AND x.provider=@{ratings} AND x.external_id ~ @{rating_id})",
 Some("ordered") if input["enabled"].is_boolean()=>"UPDATE mymedia.maintenance SET ordered=$1::bool",
 Some("retry")=>"UPDATE mymedia.notice SET due=now(),attempts=0,status='等待' WHERE id=$1::bigint AND status='发送失败'",
 Some("rule")=>"INSERT INTO mymedia.organize_rule(library_id,source,target,action)
 SELECT id,$2,$3,$4 FROM mymedia.library
 WHERE id=($1)::uuid AND NOT retired AND kind IN ('movie','series','anime','documentary')
 AND $2=ANY(roots) AND $3=ANY(roots)
 ON CONFLICT(library_id) DO UPDATE SET source=excluded.source,target=excluded.target,action=excluded.action,since=now()",
 Some("disable")=>"DELETE FROM mymedia.organize_rule WHERE library_id=$1::uuid",
 Some("refresh")|Some("identify")=>return identify(&s,&input).await,
 _=>return Err(error(db::invalid("操作不可用或同步已关闭")))
 };
    let keys: &[&str] = match action {
        "sync" | "ratings" => &[],
        "ordered" => &["enabled"],
        "rule" => &["id", "source", "target", "mode"],
        _ => &["id"],
    };
    let mut query = sql_query(db::projection::render(sql)).into_boxed::<diesel::pg::Pg>();
    for &key in keys {
        let param = match &input[key] {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            Value::Bool(b) => Some(b.to_string()),
            _ => None,
        };
        query = query.bind::<diesel::sql_types::Nullable<Text>, _>(param);
    }
    let n = query
        .execute(&mut s.database.conn().await.map_err(error)?)
        .await
        .map_err(|_| error(db::invalid("请检查编号和根目录")))?;
    if n == 0 {
        return Err(error(db::invalid(
            "记录不可用、已锁定或已变化，请刷新后重试",
        )));
    }
    Ok(Json(Value::Bool(true)))
}

async fn identify(s: &System, input: &Value) -> Response {
    let mut conn = s.database.conn().await.map_err(error)?;
    let identify = input["action"] == "identify";
    let field = |key: &str| match &input[key] {
        Value::Number(n) => n.to_string(),
        v => v.as_str().unwrap_or_default().to_owned(),
    };
    let id = field("id");
    let bid = if identify {
        field("bid")
    } else {
        String::new()
    };
    let changed=conn.build_transaction().repeatable_read().run::<_,diesel::result::Error,_>(async |c|{
        let rows=sql_query(crate::infrastructure::db::projection::render("SELECT c.provider,c.external_id,c.path,c.meta_tmdb_hint,c.meta_automatic,
          cardinality(c.locked) AS locks,c.meta_group_id,l.kind,t.kind target_kind,t.tmdb_id::text mapped,g.air::text
          FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
          LEFT JOIN mymedia.episode_target t ON t.bangumi_episode=nullif($3,'')::integer AND @{target:episode}
          LEFT JOIN mymedia.guide_episode g ON g.provider=$4 AND g.mapping='' AND g.language=l.language
            AND g.external_id=t.tmdb_id::text AND g.season=t.season AND g.episode=t.episode
          WHERE c.id=$1::uuid AND c.revision=$2::bigint AND NOT c.removed AND NOT c.held AND NOT l.retired
            AND c.refresh_hold IS NULL AND c.claim IS NULL AND c.missing_since IS NULL FOR UPDATE OF c"))
            .bind::<Text,_>(&id).bind::<Text,_>(field("revision")).bind::<Text,_>(&bid)
            .bind::<Text,_>(scan::GUIDE_PROVIDER).load::<ValueRow>(c).await?;
        let [row]=rows.as_slice() else{return Ok(false)};
        let Some(air)=scan::maintenance(&row.data,identify,&field("air")) else{return Ok(false)};
        if identify{
            sql_query("INSERT INTO mymedia.anime_identification(item_id,fingerprint,bangumi_episode,air)
              SELECT id,fingerprint,$2::integer,nullif($3,'')::date FROM mymedia.catalog_item WHERE id=$1::uuid
              ON CONFLICT(item_id) DO UPDATE SET fingerprint=excluded.fingerprint,bangumi_episode=excluded.bangumi_episode,
                air=excluded.air,verified_kind=NULL,verified_tmdb_id=NULL,verified_season=NULL,verified_episode=NULL")
                .bind::<Text,_>(&id).bind::<Text,_>(&bid).bind::<Text,_>(air).execute(c).await?;
        }
        sql_query("UPDATE mymedia.catalog_item SET refresh_at=now(),force_refresh=true,revision=revision+1 WHERE id=$1::uuid")
            .bind::<Text,_>(&id).execute(c).await?;
        Ok(true)
    }).await.map_err(|_|error(db::invalid("无法核实目标分集，请检查分集编号并重新采集")))?;
    if !changed {
        return Err(error(db::invalid(
            "记录不可用、已锁定或已变化，请刷新后重试",
        )));
    }
    Ok(Json(Value::Bool(true)))
}
