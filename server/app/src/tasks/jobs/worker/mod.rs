use crate::infrastructure::db::{PooledConn, Result, offline};
use crate::{
    infrastructure::db, infrastructure::db::Database, infrastructure::resources,
    infrastructure::telemetry, ingestion::scanner,
};
use connectrpc::{ConnectError, ErrorCode};
use diesel::OptionalExtension;
use diesel::sql_types::{Array, Double, Integer, Text};
use diesel::{QueryableByName, sql_query};
use diesel_async::AsyncConnection;
use diesel_async::RunQueryDsl;
use std::env;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

#[derive(QueryableByName)]
struct Job {
    #[diesel(sql_type=Text)]
    library: String,
    #[diesel(sql_type=Integer)]
    completed_roots: i32,
    #[diesel(sql_type=Integer)]
    checkpoint_files: i32,
    #[diesel(sql_type=Integer)]
    retries: i32,
    #[diesel(sql_type=diesel::sql_types::BigInt)]
    wait_ms: i64,
    #[diesel(sql_type=Text)]
    id: String,
    #[diesel(sql_type=Text)]
    lease: String,
    #[diesel(sql_type=Array<Text>)]
    roots: Vec<String>,
    #[diesel(sql_type=Array<Text>)]
    unavailable: Vec<String>,
}

async fn notices(c: &mut db::Conn, rows: Vec<db::ValueRow>) -> diesel::QueryResult<()> {
    let mut batch = Vec::new();
    for row in rows {
        let fields = row.data;
        if let Some((category, message)) = media_organizer_core::scan_notice(
            fields["status"].as_str().unwrap_or_default(),
            fields["files"].as_i64().unwrap_or_default() as i32,
            fields["offline"] == true,
        ) {
            batch.push(serde_json::json!([category, fields["name"], message]));
        }
    }
    db::insert(
        c,
        "INSERT INTO mymedia.notice(category,library,reason)",
        &["text", "text", "text"],
        &batch,
    )
    .await
}

async fn claim(mut c: PooledConn) -> Result<Option<Job>> {
    (*c).transaction::<_,diesel::result::Error,_>(async |conn|{
        // Serialize admissions only, never the filesystem walk.
        sql_query("SELECT pg_advisory_xact_lock(484917303)").execute(conn).await?;
        let failed=sql_query("UPDATE mymedia.scan s SET status='failed',reason='前置任务未成功',updated=now(),retry_at=NULL
            FROM mymedia.scan parent,mymedia.library l WHERE l.id=s.library_id AND s.status='queued' AND parent.id=s.depends_on AND parent.status IN ('failed','cancelled')
            RETURNING s.status,s.files,l.name,cardinality(l.unavailable)>0 AS offline")
            .load(conn).await?;
        notices(conn,failed).await?;
        sql_query(
        "WITH active AS (SELECT count(*) AS n FROM mymedia.scan WHERE status='running' AND expires>now()),
        next AS (
            SELECT q.id,q.updated FROM mymedia.scan q JOIN mymedia.library lib ON lib.id=q.library_id AND NOT lib.retired
            CROSS JOIN active CROSS JOIN mymedia.settings cfg
            WHERE ((q.status='queued' AND (q.retry_at IS NULL OR q.retry_at<=now())) OR (q.status='running' AND q.expires<=now()))
            AND (q.trigger_kind NOT IN ('event','cron','reconcile','recovery') OR NOT (lib.roots <@ lib.unavailable))
            AND (q.depends_on IS NULL OR EXISTS(SELECT FROM mymedia.scan p WHERE p.id=q.depends_on AND p.status='completed'))
            AND NOT EXISTS(SELECT FROM mymedia.file_plan p WHERE p.library_id=q.library_id AND p.status='running')
            AND active.n<CASE WHEN $1 THEN 1 ELSE cfg.scan_limit END
            AND (q.trigger_kind<>'cron' OR NOT lib.idle_only OR active.n=0)
            ORDER BY q.priority DESC,q.created_at,q.id LIMIT 1 FOR UPDATE OF q SKIP LOCKED
        )
        UPDATE mymedia.scan s SET status='running',lease=gen_random_uuid(),retry_at=NULL,reason='',speed=0,
            expires=now()+interval '15 seconds',updated=now(),attempts=s.attempts+1,files=s.checkpoint_files,
            expected=COALESCE((SELECT files FROM mymedia.scan old WHERE old.library_id=s.library_id AND old.status='completed' ORDER BY created_at DESC LIMIT 1),0)
        FROM next,mymedia.library l WHERE s.id=next.id AND l.id=s.library_id
        RETURNING s.id::text,s.lease::text,s.library_id::text AS library,s.retries,l.roots,
            CASE WHEN s.trigger_kind IN ('event','cron','reconcile','recovery') THEN l.unavailable ELSE '{}' END AS unavailable,
            s.completed_roots,s.checkpoint_files,
            GREATEST(0,extract(epoch FROM (now()-next.updated))*1000)::bigint AS wait_ms")
        .bind::<diesel::sql_types::Bool,_>(resources::playback_active()).get_result(conn).await.optional()
    }).await.map_err(offline)
}

async fn progress(
    pool: &db::Db,
    job: &Job,
    files: i32,
    status: &str,
    reason: &str,
    speed: f64,
    roots: i32,
) -> Result<bool> {
    let mut c = db::connection(pool).await?;
    c.build_transaction().run::<_,diesel::result::Error,_>(async |conn|{
    let rows = sql_query(
        "UPDATE mymedia.scan s SET status=$1,reason=$2,files=$3,updated=now(),speed=$6,
            checkpoint_files=CASE WHEN completed_roots<$7 THEN $3 ELSE checkpoint_files END,completed_roots=$7,
            expires=now()+interval '15 seconds'
        FROM mymedia.library l WHERE s.library_id=l.id AND s.id=$4::uuid AND lease=$5::uuid AND status='running' AND expires>now()
        RETURNING s.status,s.files,l.name,cardinality(l.unavailable)>0 AS offline",
    )
    .bind::<Text, _>(status)
    .bind::<Text, _>(reason)
    .bind::<Integer, _>(files)
    .bind::<Text, _>(&job.id)
    .bind::<Text, _>(&job.lease)
    .bind::<Double,_>(speed).bind::<Integer,_>(roots)
    .load::<db::ValueRow>(conn).await?;
    let updated=rows.len()==1;
    notices(conn,rows).await?;
    Ok(updated)
    }).await.map_err(offline)
}

#[derive(Clone, Copy)]
pub struct RetryPolicy {
    limit: i32,
    base: i32,
    timeout: Duration,
}

impl RetryPolicy {
    pub fn load() -> std::io::Result<Self> {
        fn read(
            name: &str,
            default: i32,
            bounds: std::ops::RangeInclusive<i32>,
        ) -> std::io::Result<i32> {
            if env::var_os(name).is_none() {
                return Ok(default);
            }
            env::var(name)
                .ok()
                .and_then(|s| s.parse().ok())
                .filter(|n| bounds.contains(n))
                .ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        format!("{name} 应在 {bounds:?} 范围内"),
                    )
                })
        }
        Ok(Self {
            timeout: Duration::from_secs(
                read("MYMEDIA_SCAN_TIMEOUT_SECONDS", 3600, 1..=86400)? as u64
            ),
            limit: read("MYMEDIA_SCAN_RETRIES", 3, 0..=10)?,
            base: read("MYMEDIA_SCAN_RETRY_SECONDS", 10, 1..=3600)?,
        })
    }

    fn delay(&self, retries: i32) -> Option<i32> {
        (retries < self.limit).then(|| (self.base << retries).min(3600))
    }

    async fn fail(&self, pool: &db::Db, job: &Job, files: i32, reason: &str) -> Result<()> {
        let Some(delay) = self.delay(job.retries) else {
            progress(pool, job, files, "failed", reason, 0.0, job.completed_roots).await?;
            return Ok(());
        };
        let mut c = db::connection(pool).await?;
        sql_query(
            "UPDATE mymedia.scan SET status='queued',lease=NULL,expires=NULL,
            retries=retries+1,retry_at=now()+make_interval(secs=>$1::integer),
            reason=$2,files=$3,updated=now()
            WHERE id=$4::uuid AND lease=$5::uuid AND status='running' AND expires>now()",
        )
        .bind::<Integer, _>(delay)
        .bind::<Text, _>(format!(
            "{reason}，至少等待 {delay} 秒后自动重试（{}/{}）",
            job.retries + 1,
            self.limit
        ))
        .bind::<Integer, _>(files)
        .bind::<Text, _>(&job.id)
        .bind::<Text, _>(&job.lease)
        .execute(&mut c)
        .await
        .map_err(offline)?;
        Ok(())
    }
}

fn scan_failure(error: &ConnectError) -> &str {
    // The scanner uses invalid_argument for user-facing diagnostics. Keep
    // infrastructure errors out of the persisted, client-visible task reason.
    if error.code == ErrorCode::InvalidArgument
        && let Some(message) = error.message.as_deref()
        && !message.is_empty()
    {
        return message;
    }
    "媒体目录不可用或读取失败"
}

async fn run(pool: &db::Db, job: Job, policy: &RetryPolicy) -> Result<()> {
    let _active = telemetry::Counter::enter(&telemetry::ACTIVE);
    telemetry::CLAIMS.fetch_add(1, Relaxed);
    telemetry::QUEUE_MS.fetch_add(job.wait_ms as u64, Relaxed);
    let mut job = job;
    let start = std::time::Instant::now();
    let mut base = job.checkpoint_files;
    let deadline = tokio::time::sleep(policy.timeout);
    tokio::pin!(deadline);
    let mut first_failure = None;
    for root in std::mem::take(&mut job.roots)
        .into_iter()
        .skip(job.completed_roots as usize)
    {
        // Automatic scans defer offline roots to the recovery scan. Manual
        // scans still probe each path so a user can verify a remount early.
        if job.unavailable.contains(&root) {
            if first_failure.is_none() {
                job.completed_roots += 1;
            }
            continue;
        }
        let (tx, rx) = tokio::sync::watch::channel((0, 0));
        let speed = |n: i32| {
            (n - base - rx.borrow().1).max(0) as f64 / start.elapsed().as_secs_f64().max(0.001)
        };
        // A flush may hold the scan row while awaiting COMMIT. Keep polling it
        // even when the heartbeat is waiting to update the same row.
        let result = {
            let worker = scanner::scan(
                pool,
                scanner::Lease {
                    id: job.id.clone(),
                    token: job.lease.clone(),
                    library: job.library.clone(),
                },
                root,
                tx,
            );
            let heartbeat = async {
                loop {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    let n = job.checkpoint_files + rx.borrow().0;
                    if !progress(pool, &job, n, "running", "", speed(n), job.completed_roots)
                        .await?
                    {
                        return Ok(());
                    }
                }
            };
            tokio::select! {
                result=worker=>Some(result),
                stopped=heartbeat=>return stopped,
                _=&mut deadline=>None
            }
        };
        let Some(result) = result else {
            let n = job.checkpoint_files + rx.borrow().0;
            return policy.fail(pool, &job, n, "扫描超时").await;
        };
        let n = match result {
            Ok(n) => n,
            Err(error) => {
                first_failure.get_or_insert(error);
                continue;
            }
        };
        job.checkpoint_files += n;
        // Only the contiguous successful prefix can be skipped on retry.
        if first_failure.is_none() {
            job.completed_roots += 1;
        }
        if !progress(
            pool,
            &job,
            job.checkpoint_files,
            "running",
            "",
            speed(job.checkpoint_files),
            job.completed_roots,
        )
        .await?
        {
            return Ok(());
        }
        base += rx.borrow().1;
    }
    if let Some(error) = first_failure {
        return policy
            .fail(pool, &job, job.checkpoint_files, scan_failure(&error))
            .await;
    }
    progress(
        pool,
        &job,
        job.checkpoint_files,
        "completed",
        if job.unavailable.is_empty() {
            ""
        } else {
            "已跳过离线目录，恢复后自动补扫"
        },
        0.0,
        job.completed_roots,
    )
    .await?;
    Ok(())
}

const MAX_SCANS: usize = 4;

pub(crate) struct ScanQueue {
    wake: Arc<tokio::sync::Notify>,
    slots: Arc<tokio::sync::Semaphore>,
}

impl Default for ScanQueue {
    fn default() -> Self {
        Self {
            wake: Default::default(),
            slots: Arc::new(tokio::sync::Semaphore::new(MAX_SCANS)),
        }
    }
}

impl ScanQueue {
    pub(crate) fn notifier(&self) -> Arc<tokio::sync::Notify> {
        self.wake.clone()
    }
    pub(crate) fn notify(&self) {
        self.wake.notify_one()
    }
    pub(crate) fn available(&self, limit: usize) -> usize {
        limit.saturating_sub(MAX_SCANS - self.slots.available_permits())
    }

    pub async fn worker(self: Arc<Self>, database: Arc<Database>, policy: RetryPolicy) {
        self.wake.notify_one();
        loop {
            tokio::select! {
             _=tokio::time::sleep(Duration::from_secs(10))=>{},
             _=self.wake.notified()=>{}
            }
            let Ok(pool) = database.ready().await else {
                continue;
            };

            if let Ok(mut c) = db::connection(pool).await
                && sql_query(
                    "SELECT mymedia.publish_batch(100)
                    WHERE EXISTS(SELECT FROM mymedia.outbox WHERE published IS NULL)",
                )
                .execute(&mut c)
                .await
                .is_err()
            {
                tracing::warn!("outbox publication failed");
            }
            while let Ok(permit) = self.slots.clone().try_acquire_owned() {
                let Ok(Some(job)) = claim_match(pool).await else {
                    break;
                };
                let wake = self.notifier();
                let pool = pool.clone();
                tokio::spawn(async move {
                    if run(&pool, job, &policy).await.is_err() {
                        tracing::warn!("scan interrupted, lease recovery pending");
                    }
                    drop(permit);
                    wake.notify_one();
                });
            }
        }
    }
}

async fn claim_match(pool: &db::Db) -> Result<Option<Job>> {
    claim(db::connection(pool).await?).await
}

#[cfg(test)]
#[path = "../../../../../tests/app/tasks/jobs/worker/tests.rs"]
mod tests;
