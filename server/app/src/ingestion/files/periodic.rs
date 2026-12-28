use crate::infrastructure::db::ValueRow;
use crate::{
    infrastructure::db::{self, Result, invalid, offline},
    infrastructure::db::{TextRow, TupleRow},
};
use diesel::{
    sql_query,
    sql_types::{BigInt, Integer, Nullable, Text},
};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
pub(crate) struct Schedule {
    revision: i64,
    days: i32,
    #[serde(default)]
    cron: String,
    rate: i32,
    delay: i32,
    #[serde(default, rename = "mibPerSecond")]
    mib_per_second: Option<i32>,
    #[serde(default, rename = "cpuPercent")]
    cpu_percent: Option<i32>,
}

pub(crate) async fn get(c: &mut db::Conn, id: &str) -> Result<Value> {
    let row = sql_query(
        "SELECT coalesce(s.cron,'') AS cron, coalesce(s.days,0) AS days, s.due,
         coalesce(s.cpu_percent,100) AS \"cpuPercent\", coalesce(s.mib_per_second,0) AS \"mibPerSecond\",
         coalesce(s.rate,3) AS rate, coalesce(s.revision,0) AS revision
        FROM mymedia.library l LEFT JOIN mymedia.deep_schedule s ON s.library_id=l.id
        WHERE l.id=$1::uuid AND NOT retired AND kind IN ('movie','series','anime','documentary')",
    )
    .bind::<Text, _>(id)
    .get_result::<ValueRow>(c)
    .await
    .map_err(|_| invalid("请选择视频库"))?;
    serde_json::from_value(row.data).map_err(offline)
}

pub(crate) async fn save(c: &mut db::Conn, id: &str, s: Schedule) -> Result<Value> {
    if !(1..=100).contains(&s.cpu_percent.unwrap_or(100))
        || !(0..=1024).contains(&s.mib_per_second.unwrap_or(0))
        || !matches!(s.days, 0 | 1 | 7)
        || !(1..=3).contains(&s.rate)
        || !(0..=10080).contains(&s.delay)
    {
        return Err(invalid("请检查周期、速率与首次执行时间"));
    }
    let cron = s.cron.trim();
    let when = crate::library::cron::next(cron)?;
    if !cron.is_empty() && s.days != 0 {
        return Err(invalid("请选择一种深检计划"));
    }
    let row=sql_query("WITH saved AS (
        INSERT INTO mymedia.deep_schedule(library_id,days,rate,due,mib_per_second,cron,cpu_percent)
        SELECT l.id,$2,$3,CASE WHEN $7<>'' THEN NULLIF($8,'')::timestamptz WHEN $2<>0 THEN now()+make_interval(mins=>$4) END,coalesce($6,old.mib_per_second,0),$7,coalesce($9,old.cpu_percent,100)
        FROM mymedia.library l LEFT JOIN mymedia.deep_schedule old ON old.library_id=l.id
        WHERE l.id=$1::uuid AND NOT retired AND kind IN ('movie','series','anime','documentary')
        AND coalesce(old.revision,0)=$5
        ON CONFLICT(library_id) DO UPDATE SET cpu_percent=excluded.cpu_percent,cron=excluded.cron,mib_per_second=excluded.mib_per_second,days=excluded.days,rate=excluded.rate,due=excluded.due,
        revision=mymedia.deep_schedule.revision+1 WHERE mymedia.deep_schedule.revision=$5
        RETURNING library_id,days,cron
    ), cancelled AS (
        DELETE FROM mymedia.deep_check d USING mymedia.catalog_item c,saved s
        WHERE s.days=0 AND s.cron='' AND c.library_id=s.library_id AND d.item_id=c.id AND d.automatic AND d.status='queued'
    ) SELECT library_id::text data FROM saved")
        .bind::<Text,_>(id).bind::<Integer,_>(s.days).bind::<Integer,_>(s.rate)
        .bind::<Integer,_>(s.delay).bind::<BigInt,_>(s.revision).bind::<Nullable<Integer>,_>(s.mib_per_second)
        .bind::<Text,_>(cron).bind::<Text,_>(when).bind::<Nullable<Integer>,_>(s.cpu_percent).load::<TextRow>(c).await.map_err(offline)?;
    if row.is_empty() {
        return Err(invalid("计划已变化，请刷新后重试"));
    }
    get(c, id).await
}

// Advance the schedule and enqueue eligible files in the same transaction.
pub(super) async fn enqueue(pool: &db::Db) -> Result<()> {
    let mut conn = db::connection(pool).await?;
    let Some(job) = sql_query(
        "SELECT s.library_id, s.cron FROM mymedia.deep_schedule s
        JOIN mymedia.library l ON l.id=s.library_id WHERE NOT l.retired AND s.due<=now()
        ORDER BY s.due,s.library_id LIMIT 1",
    )
    .load::<TupleRow>(&mut *conn)
    .await
    .map_err(offline)?
    .pop() else {
        return Ok(());
    };
    let [library, cron]: [String; 2] = serde_json::from_value(job.data).map_err(offline)?;
    let next = crate::library::cron::next(&cron)?;
    sql_query("WITH batch AS (
        UPDATE mymedia.deep_schedule s SET due=CASE WHEN s.cron<>'' THEN NULLIF($3,'')::timestamptz
        ELSE s.due+make_interval(days=>s.days*(1+floor(extract(epoch FROM now()-s.due)/(86400*s.days))::int)) END
        WHERE s.library_id=$1::uuid AND s.cron=$2 AND s.due<=now() AND (s.days>0 OR s.cron<>'')
        AND EXISTS(SELECT FROM mymedia.library l WHERE l.id=s.library_id AND NOT l.retired)
        RETURNING s.library_id
    )
    INSERT INTO mymedia.deep_check(item_id,fingerprint,due,automatic)
    SELECT f.id,f.fingerprint,now(),true FROM batch b JOIN mymedia.review_file f USING(library_id)
    LEFT JOIN mymedia.deep_check d ON d.item_id=f.id
    WHERE d.item_id IS NULL OR d.status='failed' OR (d.status='done' AND f.fingerprint<>d.fingerprint)
    ON CONFLICT(item_id) DO UPDATE SET fingerprint=excluded.fingerprint,due=now(),
        status='queued',automatic=true,finding_count=0,updated=now()
    WHERE mymedia.deep_check.status='failed' OR (mymedia.deep_check.status='done' AND mymedia.deep_check.fingerprint<>excluded.fingerprint)")
        .bind::<Text,_>(library).bind::<Text,_>(cron).bind::<Text,_>(next).execute(&mut conn).await.map_err(offline)?;
    Ok(())
}
