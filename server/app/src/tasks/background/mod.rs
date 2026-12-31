use crate::infrastructure::db::limits::{capacity, cpus};
use crate::infrastructure::leases::table;
use crate::{
    infrastructure::db::ValueRow,
    infrastructure::db::uuid,
    infrastructure::db::{Conn, Result, invalid, offline},
    infrastructure::resources,
    media::captions::review_frames,
};
use crate::{
    infrastructure::db::{self, Database},
    ingestion::files::deep,
};
use diesel::{
    sql_query,
    sql_types::{BigInt, Bool, Integer, Nullable, Text},
};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::Value;
use std::{sync::Arc, time::Duration};
use tokio::time::sleep;

mod analysis;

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

pub(crate) async fn retry_caption(pool: &db::Db, item: &str, prefix: &str) -> Result<()> {
    let mut c = db::connection(pool).await?;
    let row = sql_query(
        "SELECT j.control FROM mymedia.subtitle_job j
        JOIN mymedia.catalog_item c ON c.id=j.item_id AND c.fingerprint=j.version
        JOIN mymedia.library l ON l.id=c.library_id AND l.language=j.language
        WHERE j.item_id=$1::uuid AND j.status='failed' AND starts_with(c.fingerprint,$2)
        AND NOT c.removed AND NOT l.retired",
    )
    .bind::<Text, _>(item)
    .bind::<Text, _>(prefix)
    .get_result::<ValueRow>(&mut c)
    .await
    .map_err(offline)?;
    let token = row.data["control"]
        .as_str()
        .ok_or_else(|| invalid("字幕任务已变化"))?;
    control(
        &mut c,
        Control {
            kind: "subtitle".into(),
            action: "retry".into(),
            tokens: vec![token.to_owned()],
            priority: None,
        },
    )
    .await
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
        db::subtitle_filters::render("AND {{controllable}}")
    } else {
        String::new()
    };
    // Lock in item order. An obsolete selection aborts the entire batch.
    let sql = if change.kind == "metadata" {
        let current = db::projection::render("@{metadata_status}");
        format!("WITH selected AS MATERIALIZED (
        SELECT item_id FROM mymedia.metadata_queue WHERE control=ANY($1::text[]::uuid[])
        AND {current} IN {allowed} ORDER BY item_id FOR UPDATE
        ) UPDATE mymedia.catalog_item SET claim=NULL,claimed_until=NULL,
            refresh_priority=coalesce($3,refresh_priority),
            refresh_hold=CASE WHEN $2 IN ('paused','cancelled') THEN $2 WHEN $2='' THEN refresh_hold END,
            refresh_at=CASE WHEN $2='queued' THEN now() WHEN $2='' THEN refresh_at END
        WHERE id IN (SELECT item_id FROM selected) AND (SELECT count(*) FROM selected)=$4")
    } else {
        let name = table(&change.kind)?;
        format!(
            "WITH selected AS MATERIALIZED (
        SELECT item_id FROM mymedia.{name} WHERE control=ANY($1::text[]::uuid[])
        AND status IN {allowed} {guard} ORDER BY item_id FOR UPDATE
    ) UPDATE mymedia.{name} SET updated=now(),lease=NULL,
    status=coalesce(nullif($2,''),status), priority=coalesce($3,priority)
    WHERE item_id IN (SELECT item_id FROM selected) AND (SELECT count(*) FROM selected)=$4"
        )
    };
    let changed = sql_query(sql)
        .bind::<diesel::sql_types::Array<Text>, _>(&change.tokens)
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
            let due = crate::library::cron::next(cron)?;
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
    let mut snapshot = c.build_transaction().read_only().repeatable_read()
        .run::<_,diesel::result::Error,_>(async |c| {
            let rows=sql_query(db::projection::render(include_str!("dashboard.sql")))
                .bind::<Text, _>(page.kind)
                .bind::<Text, _>(page.bucket)
                .bind::<Integer, _>(page.offset.clamp(0, i32::MAX - 100))
                .bind::<Bool, _>(resources::playback_active())
                .load::<ValueRow>(c).await?;
            let mut snapshot=ValueRow::with_children(rows,&["playing","cooldownLeft","speed","pending"],"kind","recent")?;
            let settings=sql_query("SELECT kind,cron,minutes,due,mymedia.in_window(kind) AS open,
                slots,cooldown,revision,idle,retries,delay FROM mymedia.work_limit ORDER BY kind")
                .load::<ValueRow>(c).await?;
            let mut windows=Vec::new();
            let mut limits=Vec::new();
            for row in settings {
                let v=row.data;
                if v["kind"]!="deep" {
                    windows.push(serde_json::json!({"kind":v["kind"],"cron":v["cron"],"minutes":v["minutes"],"due":v["due"],"open":v["open"]}));
                }
                let mut limit=serde_json::json!({"kind":v["kind"],"slots":v["slots"],"cooldown":v["cooldown"],"revision":v["revision"]});
                if v["kind"]!="file" {
                    for k in ["idle","retries","delay"] {if !v[k].is_null(){limit[k]=v[k].clone();}}
                }
                limits.push(limit);
            }
            snapshot["windows"]=Value::Array(windows);
            snapshot["limits"]=Value::Array(limits);
            Ok(snapshot)
        }).await.map_err(offline)?;
    if let Some(rows) = snapshot["recent"].as_array_mut() {
        for row in rows {
            if let Some(duration) = row
                .as_object_mut()
                .and_then(|fields| fields.remove("review_duration"))
                .and_then(|value| value.as_f64())
            {
                row["phase"] = "frame_review".into();
                row["total"] = review_frames(duration).into();
            }
        }
    }
    Ok(snapshot)
}

// The same four lanes serve both queues. Only poll segment analysis when
// no deep check was claimed, including when a running lease was revoked.
async fn tick(pool: &db::Db, schedule: bool) -> Result<()> {
    if !deep::tick(pool, schedule).await? {
        analysis::tick(pool).await?;
    }
    Ok(())
}

pub(crate) async fn worker(database: Arc<Database>) {
    let mut workers = tokio::task::JoinSet::new();
    for lane in 0..4 {
        let database = database.clone();
        workers.spawn(async move {
            sleep(Duration::from_millis(lane * 400)).await;
            loop {
                sleep(Duration::from_secs(5)).await;
                if let Ok(pool) = database.ready().await
                    && tick(pool, lane == 0).await.is_err()
                {
                    tracing::warn!("deep queue unavailable");
                }
            }
        });
    }
    while workers.join_next().await.is_some() {}
}
