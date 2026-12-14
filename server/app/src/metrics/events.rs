use crate::{
    db::{self, Result, invalid, offline},
    viewing::Data,
};
use diesel::{
    sql_query,
    sql_types::{BigInt, Bool, Integer, Text},
};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::Value;
#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct Search {
    category: String,
    q: String,
    before: i64,
    warnings: bool,
}
#[derive(Deserialize)]
pub(crate) struct Policy {
    days: i32,
    mib: i32,
}
pub(crate) async fn read(c: &mut db::Conn, s: Search) -> Result<Value> {
    if s.q.len() > 512 || s.category.len() > 24 || s.before < 0 {
        return Err(invalid("查询无效"));
    }
    let row = sql_query(
        "SELECT json_build_object('days',days,'mib',mib,'events',coalesce((
 SELECT json_agg(t) FROM (
 SELECT id,created,category,subject,message,warning FROM mymedia.event_log
 WHERE ($1='' OR category=$1) AND ($2='' OR strpos(lower(message||' '||subject::text),lower($2))>0)
 AND ($3=0 OR id<$3) AND (NOT $4 OR warning) ORDER BY id DESC LIMIT 100
 ) t),'[]'))::text data FROM mymedia.event_policy",
    )
    .bind::<Text, _>(s.category)
    .bind::<Text, _>(s.q)
    .bind::<BigInt, _>(s.before)
    .bind::<Bool, _>(s.warnings)
    .get_result::<Data>(c)
    .await
    .map_err(offline)?;
    serde_json::from_str(&row.data).map_err(offline)
}
pub(crate) async fn save(c: &mut db::Conn, p: Policy) -> Result<()> {
    if !(1..=365).contains(&p.days) || !(1..=1024).contains(&p.mib) {
        return Err(invalid("保留天数或容量无效"));
    }
    sql_query("UPDATE mymedia.event_policy SET days=$1,mib=$2,trimmed=NULL")
        .bind::<Integer, _>(p.days)
        .bind::<Integer, _>(p.mib)
        .execute(c)
        .await
        .map_err(offline)?;
    trim(c).await
}
pub(crate) async fn trim(c: &mut db::Conn) -> Result<()> {
    sql_query("SELECT mymedia.trim_events()")
        .execute(c)
        .await
        .map_err(offline)?;
    Ok(())
}

// Never store a playback URL, request headers, device name or raw backend error.
pub(crate) async fn playback_failure(pool: &db::Db, item: &str) {
    if crate::shelf::uuid(item)
        && let Ok(mut c) = db::connection(pool).await
    {
        let _ = sql_query(
            "INSERT INTO mymedia.event_log(category,subject,message,warning)
          SELECT 'playback',id,'未能创建播放会话',true FROM mymedia.catalog WHERE id=$1::uuid",
        )
        .bind::<Text, _>(item)
        .execute(&mut c)
        .await;
    }
}
