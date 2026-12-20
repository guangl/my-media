use crate::{
    db::{self, Result, invalid, offline},
    viewing::Data,
};
use chrono::DateTime;
use diesel::{
    sql_query,
    sql_types::{BigInt, Bool, Integer, Text},
};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

static PENDING: AtomicU64 = AtomicU64::new(0);

pub(crate) fn connection_failure() {
    PENDING.fetch_add(1, Relaxed);
}

// The scheduler owns the flush. A failed or cancelled write restores the count.
struct Pending(u64);

impl Drop for Pending {
    fn drop(&mut self) {
        PENDING.fetch_add(self.0, Relaxed);
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct Search {
    category: String,
    q: String,
    pub(crate) before: i64,
    from: String,
    until: String,
    level: String,
    warnings: bool,
}
#[derive(Deserialize)]
pub(crate) struct Policy {
    days: i32,
    mib: i32,
}
pub(crate) async fn read(c: &mut db::Conn, s: &Search) -> Result<Value> {
    let time = |raw: &str| {
        if raw.is_empty() {
            return Ok(None);
        }
        DateTime::parse_from_rfc3339(raw)
            .map(|v| Some(v.timestamp_millis()))
            .map_err(|_| invalid("时间无效"))
    };
    let from = time(&s.from)?.unwrap_or(0);
    let until = time(&s.until)?.unwrap_or(253402300799999);
    if until <= from || !matches!(s.level.as_str(), "" | "info" | "warning" | "error") {
        return Err(invalid("时间范围或日志级别无效"));
    }
    if s.q.len() > 512 || s.category.len() > 24 || s.before < 0 {
        return Err(invalid("查询无效"));
    }
    let row = sql_query(
        "SELECT json_build_object('days',days,'mib',mib,'events',coalesce((
 SELECT json_agg(t) FROM (
 SELECT id,created,category,subject,message,warning,level FROM mymedia.event_log
 CROSS JOIN LATERAL (SELECT CASE WHEN NOT warning THEN 'info'
      WHEN category='playback' OR split_part(message,' ',1) IN ('failed','interrupted') THEN 'error'
      ELSE 'warning' END level) severity
 WHERE ($1='' OR category=$1) AND ($2='' OR strpos(lower(message||' '||subject::text),lower($2))>0)
 AND id<coalesce(nullif($3,0),9223372036854775807) AND (NOT $4 OR warning)
 AND created>=to_timestamp($5::bigint/1000.0) AND created<to_timestamp($6::bigint/1000.0)
 AND ($7='' OR level=$7) ORDER BY id DESC LIMIT 100
 ) t),'[]'))::text data FROM mymedia.event_policy",
    )
    .bind::<Text, _>(&s.category)
    .bind::<Text, _>(&s.q)
    .bind::<BigInt, _>(s.before)
    .bind::<Bool, _>(s.warnings)
    .bind::<BigInt, _>(from)
    .bind::<BigInt, _>(until)
    .bind::<Text, _>(&s.level)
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
    let mut failures = Pending(PENDING.swap(0, Relaxed));
    if failures.0 != 0 {
        sql_query(
            "INSERT INTO mymedia.event_log(category,subject,message,warning)
            VALUES('database',gen_random_uuid(),$1,true)",
        )
        .bind::<Text, _>(format!("获取数据库连接失败 {} 次，已恢复连接", failures.0))
        .execute(&mut *c)
        .await
        .map_err(offline)?;
        failures.0 = 0;
    }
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

pub(crate) async fn playback_summary(pool: &db::Db, session: &str, message: String, warning: bool) {
    if let Ok(mut c) = db::connection(pool).await {
        let _ = sql_query(
            "INSERT INTO mymedia.event_log(category,subject,message,warning)
             VALUES ('playback',$1::uuid,$2,$3)",
        )
        .bind::<Text, _>(session)
        .bind::<Text, _>(message)
        .bind::<diesel::sql_types::Bool, _>(warning)
        .execute(&mut c)
        .await;
    }
}
