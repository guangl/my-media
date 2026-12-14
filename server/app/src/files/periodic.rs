use crate::{
    db::{self, Result, invalid, offline},
    viewing::Data,
};
use diesel::{
    sql_query,
    sql_types::{BigInt, Integer, Text},
};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
pub(crate) struct Schedule {
    revision: i64,
    days: i32,
    rate: i32,
    delay: i32,
}

pub(crate) async fn get(c: &mut db::Conn, id: &str) -> Result<Value> {
    let row = sql_query(
        "SELECT json_build_object('days',coalesce(s.days,0),'due',s.due,
        'rate',coalesce(s.rate,3),'revision',coalesce(s.revision,0))::text data
        FROM mymedia.library l LEFT JOIN mymedia.deep_schedule s ON s.library_id=l.id
        WHERE l.id=$1::uuid AND NOT retired AND kind IN ('movie','series','anime','documentary')",
    )
    .bind::<Text, _>(id)
    .get_result::<Data>(c)
    .await
    .map_err(|_| invalid("请选择视频库"))?;
    serde_json::from_str(&row.data).map_err(offline)
}

pub(crate) async fn save(c: &mut db::Conn, id: &str, s: Schedule) -> Result<Value> {
    if !matches!(s.days, 0 | 1 | 7) || !(1..=3).contains(&s.rate) || !(0..=10080).contains(&s.delay)
    {
        return Err(invalid("请检查周期、速率与首次执行时间"));
    }
    let row=sql_query("WITH saved AS (
        INSERT INTO mymedia.deep_schedule(library_id,days,rate,due)
        SELECT l.id,$2,$3,CASE WHEN $2<>0 THEN now()+make_interval(mins=>$4) END
        FROM mymedia.library l LEFT JOIN mymedia.deep_schedule old ON old.library_id=l.id
        WHERE l.id=$1::uuid AND NOT retired AND kind IN ('movie','series','anime','documentary')
        AND coalesce(old.revision,0)=$5
        ON CONFLICT(library_id) DO UPDATE SET days=excluded.days,rate=excluded.rate,due=excluded.due,
        revision=mymedia.deep_schedule.revision+1 WHERE mymedia.deep_schedule.revision=$5
        RETURNING library_id,days
    ), cancelled AS (
        DELETE FROM mymedia.deep_check d USING mymedia.catalog c,saved s
        WHERE s.days=0 AND c.library_id=s.library_id AND d.item_id=c.id AND d.automatic AND d.status='queued'
    ) SELECT library_id::text data FROM saved")
        .bind::<Text,_>(id).bind::<Integer,_>(s.days).bind::<Integer,_>(s.rate)
        .bind::<Integer,_>(s.delay).bind::<BigInt,_>(s.revision)
        .load::<Data>(c).await.map_err(offline)?;
    if row.is_empty() {
        return Err(invalid("计划已变化，请刷新后重试"));
    }
    get(c, id).await
}

// Advance the schedule and enqueue eligible files in the same transaction.
pub(super) async fn enqueue(pool: &db::Db) -> Result<()> {
    sql_query("WITH due AS (
        SELECT s.library_id FROM mymedia.deep_schedule s JOIN mymedia.library l ON l.id=s.library_id
        WHERE NOT l.retired AND s.days>0 AND s.due<=now()
        ORDER BY s.due LIMIT 1 FOR UPDATE OF s SKIP LOCKED
    ), batch AS (
        UPDATE mymedia.deep_schedule s SET due=s.due+make_interval(days=>s.days*
        (1+floor(extract(epoch FROM now()-s.due)/(86400*s.days))::int))
        FROM due WHERE s.library_id=due.library_id RETURNING s.library_id
    )
    INSERT INTO mymedia.deep_check(item_id,fingerprint,due,automatic)
    SELECT f.id,f.fingerprint,now(),true FROM batch b JOIN mymedia.review_file f USING(library_id)
    LEFT JOIN mymedia.deep_check d ON d.item_id=f.id
    WHERE d.item_id IS NULL OR d.status='failed' OR (d.status='done' AND f.fingerprint<>d.fingerprint)
    ON CONFLICT(item_id) DO UPDATE SET fingerprint=excluded.fingerprint,due=now(),
        status='queued',automatic=true,findings='[]',updated=now()
    WHERE mymedia.deep_check.status='failed' OR (mymedia.deep_check.status='done' AND mymedia.deep_check.fingerprint<>excluded.fingerprint)")
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    Ok(())
}
