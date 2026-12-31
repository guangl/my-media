use crate::infrastructure::db::{ValueRow, subtitle_filters as filters};
use crate::{
    infrastructure::db::Database,
    infrastructure::db::TextRow,
    infrastructure::db::uuid,
    infrastructure::db::{self, Result, invalid, offline},
    infrastructure::leases,
    infrastructure::resources,
    infrastructure::translation_client::Endpoint,
    library, media,
};
use diesel::{
    sql_query,
    sql_types::{Bool, Double, Nullable, Text},
};
use diesel_async::RunQueryDsl;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use subtitle_core::{Work, providers};
use tokio::{
    sync::Notify,
    time::{Instant, sleep},
};

mod host;
mod process;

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
    let mut query = sql_query(db::values(
        &db::projection::render(&filters::render(include_str!("queue.sql"))),
        5,
        &["uuid", "bigint"],
        request.items.len(),
    ))
    .bind::<Text, _>(lib)
    .bind::<Bool, _>(request.all)
    .bind::<Bool, _>(request.review)
    .bind::<Text, _>(work)
    .bind::<Text, _>(season)
    .into_boxed::<diesel::pg::Pg>();
    for item in &request.items {
        query = query
            .bind::<Text, _>(&item.id)
            .bind::<Text, _>(&item.revision);
    }
    let count = query.execute(c).await.map_err(offline)?;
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
    let rows=sql_query(db::projection::render("SELECT f.id,f.revision::text revision,f.path,j.review,j.status,j.stage,j.detail,j.attempt,j.updated,
        coalesce(f.probe_caption_review='autoHard',false) AS automatic,
        f.fingerprint<>j.version AS stale FROM mymedia.subtitle_job j JOIN mymedia.catalog_item f ON j.item_id=f.id
        WHERE f.library_id=$1::uuid AND NOT f.removed AND ($2='' OR f.id=nullif($2,'')::uuid)
        AND ($3='' OR EXISTS(SELECT FROM mymedia.catalog_card x WHERE x.id=f.id AND @{id:x}=$3 AND ($4='' OR x.season=$4)))
        ORDER BY (j.status='running') DESC,j.updated DESC LIMIT 100"))
        .bind::<Text,_>(lib).bind::<Text,_>(item.unwrap_or_default()).bind::<Text,_>(work).bind::<Text,_>(season).load::<ValueRow>(c).await.map_err(offline)?;
    let jobs = ValueRow::list(rows);
    Ok(json!({"jobs":jobs,
        "inbox":setting("MYMEDIA_SUBTITLE_INBOX").is_some(),
        "mirror":providers::mirrors_enabled(),
        "translation":Endpoint::shared().is_some(),
        "whisper":setting("MYMEDIA_WHISPER_MODEL").is_some()}))
}

const STALE: &str = "任务已失效";
const YIELD: &str = "等待媒体目录在线且有空闲资源";

#[derive(Deserialize)]
struct Task {
    #[serde(default)]
    item_id: String,
    #[serde(default)]
    kind: String,
    // Set only after a title-based candidate wins language and timing checks.
    #[serde(skip)]
    archive_guard: OnceLock<String>,
    file_id: String,
    language: String,
    #[serde(default)]
    generated: Option<Value>,
    #[serde(default)]
    private: bool,
    #[serde(default)]
    covered: bool,
    #[serde(default)]
    timing_source: Option<String>,
    auto_fill: bool,
    review: bool,
    path: String,
    root: String,
    version: String,
    lease: String,
    digest: Option<String>,
    reserved_identity: Option<String>,
    duration: f64,
    #[serde(skip)]
    transcription_dir: OnceLock<PathBuf>,
    #[serde(skip)]
    segment_saved: Notify,
    // Keep an in-flight automatic translation alive on a playback yield.
    // Cancellation and lease loss still stop the job unconditionally.
    #[serde(skip)]
    translating: AtomicBool,
    #[serde(skip)]
    yield_translation: AtomicBool,
}
impl Task {
    fn archive_guard(&self) -> Option<&str> {
        self.archive_guard.get().map(String::as_str)
    }

    fn private_media(&self) -> bool {
        self.private
    }

    async fn heartbeat(&self, pool: &db::Db) -> Result<Option<bool>> {
        let check = || leases::heartbeat(pool, "subtitle", &self.lease, 0.);
        match check().await {
            Err(_) if self.translating.load(Ordering::Relaxed) => {
                // Retrying the heartbeat is safe. Cancelling a billed POST and
                // assuming it was never delivered is not.
                sleep(Duration::from_millis(250)).await;
                check().await
            }
            result => result,
        }
    }

    fn defer_translation(&self) -> bool {
        if !self.translating.load(Ordering::Relaxed) {
            return false;
        }
        self.yield_translation.store(true, Ordering::Relaxed);
        true
    }

    fn auto_enabled(&self) -> bool {
        setting("MYMEDIA_AUTO_CAPTION_REVIEW").as_deref() == Some("1")
            && if self.private {
                library::private_auto_captions(&self.root)
            } else {
                library::auto_import_for(&self.root)
            }
    }

    fn valid(&self) -> bool {
        subtitle_core::eligibility::valid_duration(self.duration)
            && library::check_root(&self.root).is_some_and(|p| Path::new(&self.path).starts_with(p))
            && media::same(&self.path, &self.version)
    }
    async fn stage(&self, pool: &db::Db, stage: &str) -> Work<()> {
        self.update_stage(pool, stage, 0).await
    }

    async fn reschedule(&self, pool: &db::Db, error: &str) -> Result<bool> {
        let recovery = match error {
            process::repetition::SPEECH | process::repetition::TRANSLATION
                if self.auto_fill && !self.review =>
            {
                Some((false, format!("{error}，稍后自动查找其他字幕")))
            }
            _ => providers::recovery(self.auto_fill, self.review, error),
        };
        let Some((busy, detail)) = recovery else {
            return Ok(false);
        };
        // A pause, replacement or locale change during the last request wins.
        match self.stage(pool, "检查自动重试条件").await {
            Ok(()) => {}
            Err(STALE) => return Ok(true),
            Err(error) => return Err(offline(error)),
        }
        let mut conn = db::connection(pool).await?;
        if busy
            && sql_query(filters::render(include_str!("retry.sql")))
                .bind::<Text, _>(&self.lease)
                .execute(&mut conn)
                .await
                .map_err(offline)?
                != 0
        {
            return Ok(true);
        }
        let queued = sql_query(filters::render(include_str!("defer.sql")))
            .bind::<Text, _>(&self.lease)
            .bind::<Text, _>(detail)
            .bind::<Bool, _>(busy)
            .bind::<Text, _>(&self.path)
            .bind::<Text, _>(&self.root)
            .bind::<Bool, _>(self.private)
            .execute(&mut conn)
            .await
            .map_err(offline)?;
        Ok(queued != 0)
    }

    async fn update_stage(&self, pool: &db::Db, stage: &str, frame: usize) -> Work<()> {
        let enabled = !self.auto_fill || self.auto_enabled();
        let valid = self.valid();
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
        let status = sql_query(filters::render(include_str!("stage.sql")))
            .bind::<Text, _>(&self.lease)
            .bind::<Text, _>(stage)
            .bind::<Double, _>(frame as f64)
            .bind::<Text, _>(&self.version)
            .bind::<Text, _>(&self.language)
            .bind::<Text, _>(&self.path)
            .bind::<Text, _>(&self.root)
            .bind::<Bool, _>(self.auto_fill)
            .bind::<Bool, _>(self.review)
            .bind::<Bool, _>(self.private)
            .bind::<Bool, _>(enabled)
            .bind::<Bool, _>(valid)
            .bind::<Text, _>(&self.item_id)
            .bind::<Nullable<Text>, _>(self.timing_source.as_deref())
            .bind::<Nullable<Text>, _>(self.archive_guard())
            .load::<TextRow>(&mut *conn)
            .await
            .map_err(|_| "更新进度失败")?
            .pop();
        if status.is_none_or(|row| row.data != "running") {
            return Err(STALE);
        }
        Ok(())
    }
}

async fn tick(pool: &db::Db) -> Result<()> {
    let Some(row) = sql_query(filters::render(include_str!("claim.sql")))
        .bind::<Bool, _>(resources::playback_active())
        .load::<ValueRow>(&mut *db::connection(pool).await?)
        .await
        .map_err(offline)?
        .pop()
    else {
        return Ok(());
    };
    let mut row = row;
    db::probe::receipts(
        &mut *db::connection(pool).await?,
        std::slice::from_mut(&mut row),
    )
    .await
    .map_err(offline)?;
    let data = row.data;
    let task: Task = serde_json::from_value(data).map_err(offline)?;
    let policy = subtitle_core::eligibility::Claim {
        automatic: task.auto_fill,
        review: task.review,
        covered: task.covered,
    };
    if let Some((status, detail)) = policy.stop(!task.path.is_empty(), || task.auto_enabled()) {
        sql_query(
            "UPDATE mymedia.subtitle_job SET status=$2,lease=NULL,updated=now(),
            stage='',detail=$3,retry_at=NULL
            WHERE lease=$1::uuid AND status='running'",
        )
        .bind::<Text, _>(&task.lease)
        .bind::<Text, _>(status)
        .bind::<Text, _>(detail)
        .execute(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
        return Ok(());
    }
    // Long recordings can exceed two hours. Only a durable new segment
    // renews this deadline, never a heartbeat or a cached segment.
    let budget = Duration::from_secs(7200);
    let deadline = sleep(budget);
    let work = async {
        // An upgrade may have left a frame check queued for a non-Chinese
        // target. OCR only identifies Chinese dialogue.
        if policy.skip_review(subtitle_core::language::chinese(&task.language)) {
            return Ok(("直接检查目标语言字幕".to_owned(), false));
        }
        process::run(pool, &task).await
    };
    tokio::pin!(work, deadline);
    let (state, detail, hard) = loop {
        tokio::select! {
            result=&mut work=>break match result {
                Ok((message, hard))=>("done",message,hard),
                Err(STALE)=>return Ok(()),
                Err(YIELD)=>("queued",YIELD.into(),false),
                Err(message)=>("failed",message.to_owned(),false),
            },
            _=task.segment_saved.notified()=>deadline.as_mut().reset(Instant::now()+budget),
            _=&mut deadline=>break ("failed","处理超时".into(),false),
            _=sleep(Duration::from_secs(3))=>{
                match task.heartbeat(pool).await? {
                    None=>return Ok(()),
                    Some(false) if task.defer_translation()=>{},
                    Some(false)=>break ("queued",YIELD.into(),false),
                    Some(true)=>{}
                }
            }
        }
    };
    if state == "failed" && task.reschedule(pool, &detail).await? {
        return Ok(());
    }
    if let Some(reason) = policy.follow_up(state, hard, &detail)
        && task.valid()
        && task.auto_enabled()
    {
        let queued = sql_query(filters::render(
            "UPDATE mymedia.subtitle_job j SET review=false,review_version={{review_version}},
            status='queued',lease=NULL,stage='',detail=$3,attempt=0,progress=0,updated=now(),
            failures=0,retry_at=NULL,digest=NULL,archive_identity=NULL,timing_source=NULL
            FROM mymedia.review_file f JOIN mymedia.library l ON l.id=f.library_id
            WHERE j.lease=$1::uuid AND j.status='running' AND j.language=l.language
              AND j.review AND j.auto_fill AND j.item_id=f.id AND j.version=f.fingerprint
              AND f.path=$2 AND f.problem=''
              AND {{needed|f.probe|l.language|true|false}}",
        ))
        .bind::<Text, _>(&task.lease)
        .bind::<Text, _>(&task.path)
        .bind::<Text, _>(reason)
        .execute(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
        if queued != 0 {
            return Ok(());
        }
    }
    if state == "done"
        && let Some(dir) = task.transcription_dir.get()
    {
        // Publication and indexing succeeded. Retain the original cues through
        // translation retries and playback yields until that point.
        let _ = tokio::fs::remove_dir_all(dir).await;
    }
    db::connection(pool)
        .await?
        .build_transaction()
        .run::<_, diesel::result::Error, _>(async |c| {
            let rows = sql_query(filters::render(include_str!("finish.sql")))
                .bind::<Text, _>(&task.lease)
                .bind::<Text, _>(state)
                .bind::<Text, _>(detail)
                .bind::<Bool, _>(hard)
                .bind::<Text, _>(&task.path)
                .bind::<Text, _>(&task.item_id)
                .load::<ValueRow>(c)
                .await?;
            for row in rows {
                let field = |name: &str| row.data[name].as_str().unwrap_or_default();
                if let Some((category, message)) = subtitle_core::intake::failure_notice(
                    field("status"),
                    field("provider"),
                    field("path"),
                    field("stage"),
                    field("detail"),
                ) {
                    db::item_notice(c, &task.item_id, category, &message).await?;
                }
            }
            Ok(())
        })
        .await
        .map_err(offline)
}

// Match work_claim// Match work_claim's one-minute heartbeat window. Recovery must run even when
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
                    backfill = sql_query(filters::render("INSERT INTO mymedia.subtitle_job AS j(item_id,version,status,review,language)
                        SELECT f.id,f.fingerprint,'queued',true,l.language FROM mymedia.review_file f
                        JOIN mymedia.library l ON l.id=f.library_id
                        JOIN mymedia.catalog_item c ON c.id=f.id
                        LEFT JOIN mymedia.subtitle_job old ON old.item_id=f.id
                        WHERE {{backfill}} AND f.problem=''
                          AND {{needed|f.probe|l.language|false|true}}
                        ORDER BY f.id ON CONFLICT(item_id) DO UPDATE SET status='queued',updated=now(),
                          stage='',detail='',attempt=0,retry_at=NULL,review_version={{review_version}},auto_fill=false,language=excluded.language,
                          timing_source=NULL
                        WHERE {{review_again}}"))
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

pub(crate) async fn prepare(
    w: &crate::library::prefetch::Work,
    fields: Option<&Value>,
    episode: u64,
) -> &'static str {
    if setting("MYMEDIA_AUTO_CAPTION_REVIEW").as_deref() != Some("1")
        || !library::auto_import_for(&w.root)
    {
        return "未开启自动字幕";
    }
    let result = host::prepare(w, fields, episode).await;
    match result {
        Ok(msg) => msg,
        Err(providers::UNAVAILABLE) => "来源暂不可用，稍后重试",
        Err(_) => "未获得可核实字幕，入库后复查",
    }
}
