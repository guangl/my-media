use crate::{
    background,
    db::Database,
    db::TextRow,
    db::uuid,
    db::{self, Result, invalid, offline},
    library, media, resources,
};
use diesel::{
    sql_query,
    sql_types::{Bool, Double, Text},
};
use diesel_async::RunQueryDsl;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{env, path::Path, sync::Arc, time::Duration};
use subtitle_core::Work;
use tokio::time::{sleep, timeout};

mod opensubtitles;
mod process;
mod providers;

#[cfg(test)]
mod tests;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Item {
    id: String,
    revision: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    all: bool,
    #[serde(default)]
    review: bool,
    items: Vec<Item>,
}
fn valid_scope(lib: &str, work: &str, season: &str) -> bool {
    (work.is_empty() && season.is_empty())
        || (work.starts_with(&format!("{lib}/"))
            && work.len() <= 128
            && season.len() <= 5
            && season.bytes().all(|n| n.is_ascii_digit()))
}
pub(crate) async fn queue(
    c: &mut db::Conn,
    lib: &str,
    request: Request,
    work: &str,
    season: &str,
) -> Result<Value> {
    if !uuid(lib)
        || !valid_scope(lib, work, season)
        || request.all != request.items.is_empty()
        || request.items.len() > 100
        || request
            .items
            .iter()
            .any(|i| !uuid(&i.id) || i.revision.parse::<i64>().is_err())
    {
        return Err(invalid("请指定整库或勾选 1 至 100 个文件"));
    }
    let count = sql_query(include_str!("queue.sql"))
        .bind::<Text, _>(lib)
        .bind::<Text, _>(json!(request.items).to_string())
        .bind::<Bool, _>(request.all)
        .bind::<Bool, _>(request.review)
        .bind::<Text, _>(work)
        .bind::<Text, _>(season)
        .execute(c)
        .await
        .map_err(offline)?;
    if count == 0 {
        if request.review {
            return Err(invalid("没有需要检测的影片，或任务已在排队"));
        }
        return Err(invalid(
            "没有可补全的文件。未检测到适合补全的文件，或任务已在排队",
        ));
    }
    Ok(json!({"queued":count}))
}

fn setting(key: &str) -> Option<String> {
    env::var(key).ok().filter(|s| !s.trim().is_empty())
}

pub(crate) async fn list(
    c: &mut db::Conn,
    lib: &str,
    item: Option<&str>,
    work: &str,
    season: &str,
) -> Result<Value> {
    if !uuid(lib) || !valid_scope(lib, work, season) || item.is_some_and(|id| !uuid(id)) {
        return Err(invalid("无效媒体库"));
    }
    let row=sql_query("SELECT coalesce(json_agg(r),'[]')::text data FROM (
        SELECT f.id,f.revision::text revision,f.path,j.review,j.status,j.stage,j.detail,j.attempt,j.updated,
        coalesce(f.media_info->>'captionReview'='autoHard',false) AS automatic,
        f.fingerprint<>j.version AS stale FROM mymedia.subtitle_job j JOIN mymedia.catalog f ON j.item_id=f.id
        WHERE f.library_id=$1::uuid AND NOT f.removed AND ($2='' OR f.id=nullif($2,'')::uuid)
        AND ($3='' OR EXISTS(SELECT FROM mymedia.catalog_card x WHERE x.id=f.id AND x.identity=$3 AND ($4='' OR x.season=$4)))
        ORDER BY (j.status='running') DESC,j.updated DESC LIMIT 100) r")
        .bind::<Text,_>(lib).bind::<Text,_>(item.unwrap_or_default()).bind::<Text,_>(work).bind::<Text,_>(season).get_result::<TextRow>(c).await.map_err(offline)?;
    let jobs: Value = serde_json::from_str(&row.data).map_err(offline)?;
    Ok(json!({"jobs":jobs,
        "inbox":setting("MYMEDIA_SUBTITLE_INBOX").is_some(),
        "mirror":setting("MYMEDIA_SUBTITLE_MIRROR").is_some(),
        "translation":setting("MYMEDIA_TRANSLATION_URL").is_some() && setting("MYMEDIA_TRANSLATION_TOKEN").is_some(),
        "whisper":setting("MYMEDIA_WHISPER_MODEL").is_some()}))
}

#[derive(Deserialize)]
struct Task {
    file_id: String,
    auto_fill: bool,
    review: bool,
    path: String,
    root: String,
    version: String,
    lease: String,
    digest: Option<String>,
    duration: f64,
}
impl Task {
    fn valid(&self) -> bool {
        self.duration > 0.
            && self.duration <= 6. * 3600.
            && library::check_root(&self.root).is_some_and(|p| Path::new(&self.path).starts_with(p))
            && media::same(&self.path, &self.version)
    }
    async fn stage(&self, pool: &db::Db, stage: &str) -> Work<()> {
        self.update_stage(pool, stage, 0).await
    }

    async fn update_stage(&self, pool: &db::Db, stage: &str, frame: usize) -> Work<()> {
        // Only retry checkout, never replay a subtitle operation or an uncertain write.
        let mut conn = match db::connection(pool).await {
            Ok(conn) => conn,
            Err(_) => {
                sleep(Duration::from_millis(250)).await;
                db::connection(pool)
                    .await
                    .map_err(|_| "未能获取数据库连接，请稍后重试")?
            }
        };
        let n = sql_query(
            "UPDATE mymedia.subtitle_job SET updated=now(),stage=$2,progress=$3 WHERE lease=$1::uuid",
        )
        .bind::<Text, _>(&self.lease)
        .bind::<Text, _>(stage)
        .bind::<Double, _>(frame as f64)
        .execute(&mut conn)
        .await
        .map_err(|_| "更新进度失败")?;
        if n != 1 {
            return Err("任务已失效");
        }
        Ok(())
    }
}

async fn tick(pool: &db::Db) -> Result<()> {
    let Some(row) = sql_query(include_str!("claim.sql"))
        .bind::<Bool, _>(resources::playback_active())
        .load::<TextRow>(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?
        .pop()
    else {
        return Ok(());
    };
    let task: Task = serde_json::from_str(&row.data).map_err(offline)?;
    // The eligibility join in claim.sql can stop matching while a review
    // waits behind a scan. Never retry an obsolete review as an OCR failure.
    if (task.review || task.auto_fill) && task.path.is_empty() {
        sql_query(
            "UPDATE mymedia.subtitle_job SET status='cancelled',lease=NULL,updated=now(),
            stage='',detail='影片或字幕状态已变化，取消字幕任务',retry_at=NULL
            WHERE lease=$1::uuid AND status='running'",
        )
        .bind::<Text, _>(&task.lease)
        .execute(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
        return Ok(());
    }
    let work = timeout(Duration::from_secs(7200), process::run(pool, &task));
    tokio::pin!(work);
    let (state, detail, hard) = loop {
        tokio::select! {
            result=&mut work=>break match result {
                Ok(Ok((message, hard)))=>("done",message,hard),
                Ok(Err(message))=>("failed",message.to_owned(),false),
                _=>("failed","处理超时".into(),false),
            },
            _=sleep(Duration::from_secs(3))=>{
                match background::heartbeat(pool,"subtitle",&task.lease,0.).await? {
                    None=>return Ok(()),
                    Some(false)=>break ("queued","等待媒体目录在线且有空闲资源".into(),false),
                    Some(true)=>{}
                }
            }
        }
    };
    // Sampling cannot prove absence. Leave captionReview untouched and only
    // schedule a separate, non-destructive sidecar job for new imports.
    if task.review
        && task.auto_fill
        && state == "done"
        && !hard
        && task.valid()
        && library::auto_import()
        && setting("MYMEDIA_AUTO_CAPTION_REVIEW").as_deref() == Some("1")
    {
        let queued = sql_query(
            "UPDATE mymedia.subtitle_job j SET review=false,review_version=2,
            status='queued',lease=NULL,stage='',detail=$3,attempt=0,progress=0,updated=now(),
            failures=0,retry_at=NULL,digest=NULL
            FROM mymedia.review_file f WHERE j.lease=$1::uuid AND j.status='running'
              AND j.review AND j.auto_fill AND j.item_id=f.id AND j.version=f.fingerprint
              AND f.path=$2 AND f.problem='' AND f.media_info->>'captionReview' IS NULL
              AND coalesce(f.media_info->>'chinese','')<>'yes'
              AND coalesce(f.media_info->>'sidecar','no')='no'",
        )
        .bind::<Text, _>(&task.lease)
        .bind::<Text, _>(&task.path)
        .bind::<Text, _>(&detail)
        .execute(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
        if queued != 0 {
            return Ok(());
        }
    }
    // A cancelled lease, replacement file or concurrent manual decision wins.
    sql_query("WITH finished AS (
        UPDATE mymedia.subtitle_job SET status=$2,detail=$3,updated=now(),lease=NULL,
        stage=CASE WHEN review AND $2='done' THEN '' ELSE stage END,
        review_version=CASE WHEN review AND $2 IN ('done','failed') THEN 2 ELSE review_version END
        WHERE lease=$1::uuid AND status='running' RETURNING item_id,version,review)
        UPDATE mymedia.catalog c SET revision=c.revision+1,
          media_info=c.media_info||jsonb_build_object('captionReview','autoHard')
        FROM finished j WHERE $4 AND j.review AND c.id=j.item_id AND c.fingerprint=j.version
          AND c.path=$5 AND NOT c.removed AND NOT c.held AND c.missing_since IS NULL AND c.problem=''
          AND c.media_info->>'captionReview' IS NULL
          AND coalesce(c.media_info->>'chinese','')<>'yes'
          AND coalesce(c.media_info->>'sidecar','no')<>'yes'")
        .bind::<Text,_>(&task.lease).bind::<Text,_>(state).bind::<Text,_>(detail).bind::<Bool,_>(hard).bind::<Text,_>(&task.path)
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    Ok(())
}

// Match work_claim's one-minute heartbeat window. Recovery must run even when
// all lanes are occupied or paused. Keep the digest for interrupted sidecar writes.
async fn recover_expired(pool: &db::Db) -> Result<()> {
    let count = sql_query(
        "WITH expired AS (
            SELECT item_id FROM mymedia.subtitle_job
            WHERE status='running' AND updated<now()-interval '1 minute'
            ORDER BY item_id FOR UPDATE SKIP LOCKED
        )
        UPDATE mymedia.subtitle_job j SET status='queued',lease=NULL,started=NULL,
            progress=0,stage='',detail='上次执行中断，等待重新处理',updated=now()
        FROM expired WHERE j.item_id=expired.item_id",
    )
    .execute(&mut db::connection(pool).await?)
    .await
    .map_err(offline)?;
    if count > 0 {
        tracing::info!(count, "requeued expired subtitle jobs");
    }
    Ok(())
}

pub(crate) async fn worker(database: Arc<Database>) {
    let mut workers = tokio::task::JoinSet::new();
    for lane in 0..4 {
        let database = database.clone();
        workers.spawn(async move {
            sleep(Duration::from_millis(lane * 400)).await;
            let mut backfill = lane == 0 && setting("MYMEDIA_AUTO_CAPTION_REVIEW").as_deref() == Some("1");
            loop {
                sleep(Duration::from_secs(3)).await;
                if backfill
                    && let Ok(pool) = database.ready().await
                    && let Ok(mut conn) = db::connection(pool).await
                {
                    // Include old files without a job, but leave paused and cancelled jobs alone.
                    backfill = sql_query("INSERT INTO mymedia.subtitle_job AS j(item_id,version,status,review)
                        SELECT f.id,f.fingerprint,'queued',true FROM mymedia.review_file f
                        LEFT JOIN mymedia.subtitle_job old ON old.item_id=f.id
                        WHERE (old.item_id IS NULL OR (old.review AND old.status IN ('done','failed')
                          AND old.review_version<2 AND old.version=f.fingerprint))
                          AND f.problem='' AND f.media_info IS NOT NULL AND f.media_info->>'captionReview' IS NULL
                          AND coalesce(f.media_info->>'chinese','')<>'yes'
                          AND coalesce(f.media_info->>'sidecar','no')<>'yes'
                        ORDER BY f.id ON CONFLICT(item_id) DO UPDATE SET status='queued',updated=now(),
                          stage='',detail='',attempt=0,retry_at=NULL,review_version=2,auto_fill=false
                        WHERE j.review AND j.status IN ('done','failed') AND j.review_version<2 AND j.version=excluded.version")
                        .execute(&mut conn).await.is_err();
                    if backfill { tracing::warn!("caption review backfill unavailable"); }
                }
                if let Ok(pool) = database.ready().await
                    && tick(pool).await.is_err()
                {
                    tracing::warn!("subtitle queue unavailable");
                }
            }
        });
    }
    workers.spawn(async move {
        loop {
            if let Ok(pool) = database.ready().await
                && recover_expired(pool).await.is_err()
            {
                tracing::warn!("subtitle lease recovery unavailable");
            }
            sleep(Duration::from_secs(5)).await;
        }
    });
    while workers.join_next().await.is_some() {}
}
