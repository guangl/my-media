use crate::{
    db::{self, Conn, Result, invalid, offline},
    playback,
    shelf::uuid,
    viewing::Data,
};
use diesel::{
    sql_query,
    sql_types::{BigInt, Bool, Double, Integer, Nullable, Text},
};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum Policy {
    Schedule(Window),
    Limit(Limit),
    Control(Control),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Window {
    kind: String,
    revision: i64,
    cron: String,
    minutes: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Limit {
    kind: String,
    slots: i32,
    cooldown: i32,
    revision: i64,
    idle: Option<bool>,
    retries: Option<i32>,
    delay: Option<i32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Control {
    kind: String,
    action: String,
    tokens: Vec<String>,
    priority: Option<i32>,
}

fn table(kind: &str) -> Result<&'static str> {
    match kind {
        "deep" => Ok("deep_check"),
        "segment" => Ok("segment_analysis"),
        "subtitle" => Ok("subtitle_job"),
        _ => Err(invalid("该任务需通过文件计划确认")),
    }
}

async fn control(c: &mut Conn, change: Control) -> Result<()> {
    let n = change.tokens.len();
    if !(1..=100).contains(&n) || change.tokens.iter().any(|v| !uuid(v)) {
        return Err(invalid("请选择 1 至 100 个任务"));
    }
    let (allowed, status) = match change.action.as_str() {
        "pause" => ("('queued','running')", "paused"),
        "resume" => ("('paused')", "queued"),
        "cancel" => ("('queued','running','paused')", "cancelled"),
        "retry" => ("('failed','cancelled')", "queued"),
        "priority" if change.priority.is_some_and(|v| (-10..=10).contains(&v)) => {
            ("('queued','paused')", "")
        }
        _ => return Err(invalid("无效的任务操作或优先级")),
    };
    let guard = if change.kind == "subtitle" {
        "AND NOT (status='running' AND stage='写入独立外挂')"
    } else {
        ""
    };
    // Lock in item order. An obsolete selection aborts the entire batch.
    let sql = if change.kind == "metadata" {
        format!("WITH selected AS MATERIALIZED (
        SELECT item_id FROM mymedia.metadata_queue WHERE control IN
        (SELECT value::uuid FROM jsonb_array_elements_text($1::jsonb))
        AND status IN {allowed} ORDER BY item_id FOR UPDATE
        ) UPDATE mymedia.catalog SET claim=NULL,claimed_until=NULL,
            refresh_priority=coalesce($3,refresh_priority),
            refresh_hold=CASE WHEN $2 IN ('paused','cancelled') THEN $2 WHEN $2='' THEN refresh_hold END,
            refresh_at=CASE WHEN $2='queued' THEN now() WHEN $2='' THEN refresh_at END
        WHERE id IN (SELECT item_id FROM selected) AND (SELECT count(*) FROM selected)=$4")
    } else {
        let name = table(&change.kind)?;
        format!(
            "WITH selected AS MATERIALIZED (
        SELECT item_id FROM mymedia.{name} WHERE control IN
        (SELECT value::uuid FROM jsonb_array_elements_text($1::jsonb))
        AND status IN {allowed} {guard} ORDER BY item_id FOR UPDATE
    ) UPDATE mymedia.{name} SET updated=now(),lease=NULL,
    status=coalesce(nullif($2,''),status), priority=coalesce($3,priority)
    WHERE item_id IN (SELECT item_id FROM selected) AND (SELECT count(*) FROM selected)=$4"
        )
    };
    let changed = sql_query(sql)
        .bind::<Text, _>(serde_json::json!(change.tokens).to_string())
        .bind::<Text, _>(status)
        .bind::<Nullable<Integer>, _>(if status.is_empty() {
            change.priority
        } else {
            None
        })
        .bind::<Integer, _>(n as i32)
        .execute(c)
        .await
        .map_err(offline)?;
    if changed != n {
        return Err(invalid("任务状态已变化或正在写入，请刷新"));
    }
    Ok(())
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
        RETURNING CASE WHEN EXISTS (SELECT FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
            WHERE {affected} AND NOT c.removed AND c.root=ANY(l.unavailable))
        OR ($4 AND (w.idle OR j.item_id<>(SELECT item_id FROM mymedia.{name}
        WHERE status='running' AND updated>=now()-interval '1 minute' ORDER BY started,item_id LIMIT 1)))
        THEN 'yield' ELSE 'continue' END data");
    let rows = sql_query(sql)
        .bind::<Text, _>(lease)
        .bind::<Double, _>(progress)
        .bind::<Text, _>(kind)
        .bind::<Bool, _>(playback::active())
        .load::<Data>(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
    Ok(rows.into_iter().next().map(|row| row.data == "continue"))
}

pub(super) fn capacity(kind: &str, cpus: usize) -> i32 {
    match kind {
        "metadata" => cpus.clamp(1, 4) as i32,
        "file" => 1,
        "scan" => (cpus / 2).clamp(1, 4) as i32,
        _ => (cpus / 4).clamp(1, 4) as i32,
    }
}

fn cpus() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

// Recalculate at startup, preserving paused queues and playback policies.
pub(crate) async fn tune(c: &mut Conn) -> Result<()> {
    let count = cpus();
    sql_query(
        "WITH limits AS (
        SELECT kind, CASE kind WHEN 'metadata' THEN $1 WHEN 'file' THEN 1 ELSE $2 END AS target
        FROM mymedia.work_limit
    ), tuned AS (
        UPDATE mymedia.work_limit w SET slots=l.target, revision=revision+1 FROM limits l
        WHERE w.kind=l.kind AND w.slots>0 AND w.slots<>l.target
    ) UPDATE mymedia.settings SET scan_limit=$3 WHERE singleton AND scan_limit<>$3",
    )
    .bind::<Integer, _>(capacity("metadata", count))
    .bind::<Integer, _>(capacity("deep", count))
    .bind::<Integer, _>(capacity("scan", count))
    .execute(c)
    .await
    .map_err(offline)?;
    Ok(())
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct Page {
    kind: String,
    bucket: String,
    offset: i32,
}
pub(crate) async fn dashboard(c: &mut Conn, change: Option<Policy>, page: Page) -> Result<Value> {
    match change {
        Some(Policy::Schedule(window)) => {
            if !matches!(
                window.kind.as_str(),
                "metadata" | "subtitle" | "segment" | "file"
            ) || !(1..=1440).contains(&window.minutes)
            {
                return Err(invalid("请检查定时任务类型和执行时段"));
            }
            let cron = window.cron.trim();
            let due = crate::schedule::next(cron)?;
            let changed=sql_query("UPDATE mymedia.work_limit SET cron=$1,minutes=$2,due=nullif($3,'')::timestamptz,opened_until=NULL,revision=revision+1 WHERE kind=$4 AND revision=$5")
                .bind::<Text,_>(cron).bind::<Integer,_>(window.minutes).bind::<Text,_>(due)
                .bind::<Text,_>(window.kind).bind::<BigInt,_>(window.revision).execute(c).await.map_err(offline)?;
            if changed != 1 {
                return Err(invalid("计划已变化，请刷新"));
            }
        }
        Some(Policy::Control(command)) => control(c, command).await?,
        Some(Policy::Limit(mut policy)) => {
            if policy.slots == -1 {
                policy.slots = capacity(&policy.kind, cpus());
            }
            let max = if policy.kind == "file" { 1 } else { 4 };
            if !(0..=max).contains(&policy.slots)
                || !(0..=3600).contains(&policy.cooldown)
                || policy.retries.is_some_and(|v| !(0..=5).contains(&v))
                || policy.delay.is_some_and(|v| !(5..=3600).contains(&v))
                || (policy.kind == "file"
                    && (policy.idle.is_some()
                        || policy.retries.is_some()
                        || policy.delay.is_some()))
            {
                return Err(invalid("无效的资源限制"));
            }
            let changed=sql_query("UPDATE mymedia.work_limit SET slots=$2,cooldown=$3,revision=revision+1,
            idle=coalesce($5,idle),retries=coalesce($6,retries),delay=coalesce($7,delay) WHERE kind=$1 AND revision=$4")
          .bind::<Text,_>(policy.kind).bind::<Integer,_>(policy.slots)
          .bind::<Integer,_>(policy.cooldown).bind::<BigInt,_>(policy.revision)
          .bind::<Nullable<Bool>,_>(policy.idle).bind::<Nullable<Integer>,_>(policy.retries).bind::<Nullable<Integer>,_>(policy.delay)
          .execute(c).await.map_err(offline)?;
            if changed != 1 {
                return Err(invalid("配置已变更，请刷新"));
            }
        }
        None => {}
    }
    let row = sql_query(include_str!("dashboard.sql"))
        .bind::<Text, _>(page.kind)
        .bind::<Text, _>(page.bucket)
        .bind::<Integer, _>(page.offset.clamp(0, i32::MAX - 100))
        .bind::<Bool, _>(playback::active())
        .get_result::<Data>(c)
        .await
        .map_err(offline)?;
    serde_json::from_str(&row.data).map_err(offline)
}
