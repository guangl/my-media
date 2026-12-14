use crate::{
    db::{Conn, Result, invalid, offline},
    *,
};
use diesel::{
    QueryableByName, sql_query,
    sql_types::{Array, Bool, Double, Integer, Text},
};
use std::path::{Path, PathBuf};
use tokio_stream::{StreamExt, wrappers::WatchStream};

#[derive(QueryableByName)]
struct Id {
    #[diesel(sql_type=Text)]
    id: String,
}
#[derive(QueryableByName)]
struct LibraryRow {
    #[diesel(sql_type=Text)]
    cron: String,
    #[diesel(sql_type=Text)]
    naming: String,
    #[diesel(sql_type=Text)]
    next_scan: String,
    #[diesel(sql_type=Bool)]
    idle_only: bool,
    #[diesel(sql_type=Array<Text>)]
    unavailable: Vec<String>,
    #[diesel(sql_type=Text)]
    id: String,
    #[diesel(sql_type=Text)]
    name: String,
    #[diesel(sql_type=Text)]
    kind: String,
    #[diesel(sql_type=Text)]
    language: String,
    #[diesel(sql_type=Array<Text>)]
    roots: Vec<String>,
}
#[derive(QueryableByName)]
struct Job {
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
}
#[derive(QueryableByName)]
struct TaskRow {
    #[diesel(sql_type=Text)]
    trigger_kind: String,
    #[diesel(sql_type=Text)]
    depends_on: String,
    #[diesel(sql_type=Integer)]
    priority: i32,
    #[diesel(sql_type=Integer)]
    completed_roots: i32,
    #[diesel(sql_type=Integer)]
    total_roots: i32,
    #[diesel(sql_type=Integer)]
    expected: i32,
    #[diesel(sql_type=Double)]
    speed: f64,
    #[diesel(sql_type=Text)]
    retry_at: String,
    #[diesel(sql_type=Text)]
    id: String,
    #[diesel(sql_type=Text)]
    library: String,
    #[diesel(sql_type=Text)]
    status: String,
    #[diesel(sql_type=Integer)]
    files: i32,
    #[diesel(sql_type=Text)]
    reason: String,
    #[diesel(sql_type=Integer)]
    attempts: i32,
    #[diesel(sql_type=Text)]
    updated: String,
}
pub fn check_root(raw: &str) -> Option<PathBuf> {
    let path = Path::new(raw);
    let root = db::media().canonicalize().ok()?;
    let full = path.canonicalize().ok()?;
    if !path.is_absolute() || !full.starts_with(root) || path != full || !full.is_dir() {
        return None;
    }
    let data = db::data().canonicalize().ok()?;
    if full.starts_with(&data) || data.starts_with(&full) {
        return None;
    }
    std::fs::read_dir(&full).ok()?;
    Some(full)
}
pub fn validate(roots: Vec<String>) -> Result<Vec<String>> {
    if !(1..=32).contains(&roots.len()) {
        return Err(invalid("需要 1 至 32 个目录"));
    }
    let mut paths: Vec<PathBuf> = vec![];
    for raw in roots {
        let p = check_root(raw.trim()).ok_or_else(|| {
            invalid("请使用媒体根目录下可读的绝对路径，不能包含符号链接或应用数据")
        })?;
        if paths
            .iter()
            .any(|other| other.starts_with(&p) || p.starts_with(other))
        {
            return Err(invalid("目录重复或嵌套"));
        }
        paths.push(p);
    }
    Ok(paths
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect())
}
pub async fn create(db: &db::Db, r: CreateLibraryRequest) -> Result<String> {
    if r.name.trim().is_empty()
        || r.name.len() > 160
        || !matches!(
            r.kind.as_str(),
            "movie" | "series" | "anime" | "documentary"
        )
        || r.language.trim().is_empty()
        || r.language.len() > 32
    {
        return Err(invalid("请检查媒体库名称、类型和语言"));
    }
    let paths = tokio::task::spawn_blocking(move || validate(r.roots))
        .await
        .map_err(offline)??;
    let mut c = db::connection(db).await?;
    let row = sql_query(
        "WITH created AS (
            INSERT INTO mymedia.library(name,kind,language,roots)
            VALUES($1,$2,$3,$4) RETURNING id
        ), event AS (
            INSERT INTO mymedia.outbox(event_id,object_id,revision,operation)
            SELECT gen_random_uuid(),id,1,'upsert' FROM created
        ), job AS (
            INSERT INTO mymedia.scan(library_id) SELECT id FROM created
        )
        SELECT id::text FROM created",
    )
    .bind::<Text, _>(r.name.trim())
    .bind::<Text, _>(r.kind)
    .bind::<Text, _>(r.language.trim())
    .bind::<Array<Text>, _>(paths)
    .get_result::<Id>(&mut c)
    .await
    .map_err(|e| match e {
        diesel::result::Error::DatabaseError(
            diesel::result::DatabaseErrorKind::UniqueViolation,
            _,
        ) => ConnectError::already_exists("媒体库名称已存在"),
        _ => offline(e),
    })?;
    Ok(row.id)
}
pub async fn libraries(mut c: Conn) -> Result<Vec<Library>> {
    let rows = sql_query(
        "SELECT id::text,name,kind,language,roots,cron,naming,COALESCE(next_scan::text,'') AS next_scan,idle_only,unavailable FROM mymedia.library ORDER BY created_at,id",
    )
    .load::<LibraryRow>(&mut c)
    .await
    .map_err(offline)?;
    Ok(rows
        .into_iter()
        .map(|r| Library {
            id: r.id,
            name: r.name,
            kind: r.kind,
            language: r.language,
            roots: r.roots,
            cron: r.cron,
            naming: r.naming,
            next_scan: r.next_scan,
            idle_only: r.idle_only,
            unavailable: r.unavailable,
            ..Default::default()
        })
        .collect())
}
pub async fn list(mut c: Conn, id: &str) -> Result<Vec<Task>> {
    let rows = sql_query(
        "SELECT s.id::text, l.name AS library, s.status,s.files,s.reason,s.attempts,s.updated::text,s.trigger_kind,COALESCE(s.depends_on::text,'') AS depends_on,
        s.priority,s.completed_roots,cardinality(l.roots) AS total_roots,s.expected,s.speed,COALESCE(s.retry_at::text,'') AS retry_at
        FROM mymedia.scan s JOIN mymedia.library l ON l.id=s.library_id
        WHERE $1::text='' OR s.id=CAST(NULLIF($1::text,'') AS uuid)
        ORDER BY s.updated DESC,s.id LIMIT 100",
    )
    .bind::<Text, _>(id)
    .load::<TaskRow>(&mut c)
    .await
    .map_err(offline)?;
    Ok(rows
        .into_iter()
        .map(|r| Task {
            id: r.id,
            library: r.library,
            speed: if r.status == "running" { r.speed } else { 0.0 },
            eta_seconds: if r.status == "running" && r.speed > 0.0 && r.expected > r.files {
                ((r.expected - r.files) as f64 / r.speed).ceil() as u32
            } else {
                0
            },
            status: r.status,
            priority: r.priority,
            depends_on: r.depends_on,
            trigger: r.trigger_kind,
            completed_roots: r.completed_roots as u32,
            total_roots: r.total_roots as u32,
            retry_at: r.retry_at,
            files: r.files as u32,
            reason: r.reason,
            attempts: r.attempts as u32,
            updated: r.updated,
            ..Default::default()
        })
        .collect())
}
pub async fn manage(mut c: Conn, r: ManageTaskRequest) -> Result<String> {
    use diesel_async::AsyncConnection;
    if !(-10..=10).contains(&r.priority) {
        return Err(invalid("优先级范围为 -10 至 10"));
    }
    let mut ids = r.ids;
    if ids.is_empty() {
        ids.push(r.id);
    }
    if ids.len() > 100 {
        return Err(invalid("每次最多操作 100 项"));
    }
    ids.sort();
    ids.dedup();
    let result=c.transaction::<_,diesel::result::Error,_>(async |conn|{
        let mut last=String::new();
        for id in ids {
            let query=match r.action.as_str(){
                "scan"=>"INSERT INTO mymedia.scan(library_id,priority,depends_on,trigger_kind)
                  SELECT id, $2,NULLIF($3,'')::uuid,'manual' FROM mymedia.library WHERE id=$1::uuid
                  AND ($3='' OR EXISTS (SELECT FROM mymedia.scan WHERE id=NULLIF($3,'')::uuid AND library_id<>$1::uuid AND status NOT IN ('failed','cancelled')))
                  ON CONFLICT (library_id) WHERE status IN ('queued','running','paused') DO UPDATE SET priority=GREATEST(mymedia.scan.priority,excluded.priority)
                  WHERE excluded.depends_on IS NULL OR excluded.depends_on=mymedia.scan.depends_on RETURNING id::text",
                "priority"=>"UPDATE mymedia.scan SET priority=$2,updated=now() WHERE id=$1::uuid AND $3='' AND status IN ('queued','paused') RETURNING id::text",
                _=>{last=change(conn,&id,&r.action).await?;continue}
            };
            last=sql_query(query).bind::<Text,_>(id).bind::<Integer,_>(r.priority).bind::<Text,_>(&r.depends_on)
                .get_result::<Id>(conn).await?.id;
        }
        Ok(last)
    }).await;
    result.map_err(|_| invalid("操作已回滚，请检查任务状态、媒体库及前置任务"))
}
async fn change(c: &mut AsyncPgConnection, id: &str, action: &str) -> diesel::QueryResult<String> {
    let sql = match action {
        "pause" => {
            "UPDATE mymedia.scan SET status='paused',lease=NULL,retry_at=NULL,reason='',updated=now() WHERE id=CAST($1::text AS uuid) AND status IN ('running','queued') RETURNING id::text"
        }
        "resume" => {
            "UPDATE mymedia.scan SET status='queued',updated=now() WHERE id=CAST($1::text AS uuid) AND status='paused' RETURNING id::text"
        }
        "retry" => {
            "UPDATE mymedia.scan SET status='queued',attempts=0,retries=0,checkpoint_files=0,completed_roots=0,files=0,retry_at=NULL,reason='',updated=now() WHERE id=CAST($1::text AS uuid) AND status='failed' RETURNING id::text"
        }
        "cancel" => {
            "UPDATE mymedia.scan SET status='cancelled',lease=NULL,retry_at=NULL,reason='',updated=now() WHERE id=CAST($1::text AS uuid) AND status IN ('queued','running','paused') RETURNING id::text"
        }
        _ => return Err(diesel::result::Error::RollbackTransaction),
    };
    sql_query(sql)
        .bind::<Text, _>(id)
        .get_result::<Id>(c)
        .await
        .map(|r| r.id)
}
async fn claim(mut c: Conn) -> Result<Option<Job>> {
    use diesel::OptionalExtension;
    use diesel_async::AsyncConnection;
    c.transaction::<_,diesel::result::Error,_>(async |conn|{
        // Serialize admissions only, never the filesystem walk.
        sql_query("SELECT pg_advisory_xact_lock(484917303)").execute(conn).await?;
        sql_query("UPDATE mymedia.scan s SET status='failed',reason='前置任务未成功',updated=now(),retry_at=NULL
            FROM mymedia.scan parent WHERE s.status='queued' AND parent.id=s.depends_on AND parent.status IN ('failed','cancelled')")
            .execute(conn).await?;
        sql_query(
        "WITH active AS (SELECT count(*) AS n FROM mymedia.scan WHERE status='running' AND expires>now()),
        next AS (
            SELECT q.id,q.updated FROM mymedia.scan q JOIN mymedia.library lib ON lib.id=q.library_id
            CROSS JOIN active CROSS JOIN mymedia.settings cfg
            WHERE ((q.status='queued' AND (q.retry_at IS NULL OR q.retry_at<=now())) OR (q.status='running' AND q.expires<=now()))
            AND (q.depends_on IS NULL OR EXISTS(SELECT FROM mymedia.scan p WHERE p.id=q.depends_on AND p.status='completed'))
            AND active.n<cfg.scan_limit
            AND (q.trigger_kind<>'cron' OR NOT lib.idle_only OR active.n=0)
            ORDER BY q.priority DESC,q.created_at,q.id LIMIT 1 FOR UPDATE OF q SKIP LOCKED
        )
        UPDATE mymedia.scan s SET status='running',lease=gen_random_uuid(),retry_at=NULL,reason='',speed=0,
            expires=now()+interval '15 seconds',updated=now(),attempts=s.attempts+1,files=s.checkpoint_files,
            expected=COALESCE((SELECT files FROM mymedia.scan old WHERE old.library_id=s.library_id AND old.status='completed' ORDER BY created_at DESC LIMIT 1),0)
        FROM next,mymedia.library l WHERE s.id=next.id AND l.id=s.library_id
        RETURNING s.id::text,s.lease::text,s.retries,l.roots,s.completed_roots,s.checkpoint_files,
            GREATEST(0,extract(epoch FROM (now()-next.updated))*1000)::bigint AS wait_ms")
        .get_result(conn).await.optional()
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
    let n = sql_query(
        "UPDATE mymedia.scan SET status=$1,reason=$2,files=$3,updated=now(),speed=$6,
            checkpoint_files=CASE WHEN completed_roots<$7 THEN $3 ELSE checkpoint_files END,completed_roots=$7,
            expires=now()+interval '15 seconds'
        WHERE id=$4::uuid AND lease=$5::uuid AND status='running' AND expires>now()",
    )
    .bind::<Text, _>(status)
    .bind::<Text, _>(reason)
    .bind::<Integer, _>(files)
    .bind::<Text, _>(&job.id)
    .bind::<Text, _>(&job.lease)
    .bind::<Double,_>(speed).bind::<Integer,_>(roots)
    .execute(&mut c)
    .await
    .map_err(offline)?;
    Ok(n == 1)
}
// One bounded walk. Never follow links or modify the media directory.
fn count(roots: Vec<String>, sender: tokio::sync::watch::Sender<i32>) -> Option<i32> {
    let mut n = 0;
    for root in roots {
        let p = check_root(&root)?;
        for entry in walkdir::WalkDir::new(p)
            .follow_root_links(false)
            .max_open(8)
        {
            if sender.is_closed() {
                return None;
            }
            let entry = entry.ok()?;
            if entry.file_type().is_file()
                && matches!(
                    entry
                        .path()
                        .extension()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .as_str(),
                    "mkv" | "mp4" | "mov" | "m4v" | "avi" | "ts" | "m2ts" | "webm"
                )
            {
                n += 1;
                if n % 128 == 0 {
                    sender.send_replace(n);
                }
            }
        }
    }
    Some(n)
}
#[derive(Clone, Copy)]
pub struct RetryPolicy {
    limit: i32,
    base: i32,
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
async fn run(pool: &db::Db, job: Job, policy: &RetryPolicy) -> Result<()> {
    use std::sync::atomic::Ordering::Relaxed;
    let _active = metrics::Counter::enter(&metrics::ACTIVE);
    metrics::CLAIMS.fetch_add(1, Relaxed);
    metrics::QUEUE_MS.fetch_add(job.wait_ms as u64, Relaxed);
    let mut job = job;
    let start = std::time::Instant::now();
    let base = job.checkpoint_files;
    let deadline = tokio::time::sleep(Duration::from_secs(3600));
    tokio::pin!(deadline);
    for root in std::mem::take(&mut job.roots)
        .into_iter()
        .skip(job.completed_roots as usize)
    {
        let (tx, rx) = tokio::sync::watch::channel(0);
        let mut worker = tokio::task::spawn_blocking(move || count(vec![root], tx));
        let speed = |n: i32| (n - base) as f64 / start.elapsed().as_secs_f64().max(0.001);
        loop {
            tokio::select! {
                result=&mut worker=>{
                    let Ok(Some(n))=result else {
                        let n=job.checkpoint_files+*rx.borrow();
                        return policy.fail(pool,&job,n,"媒体目录不可用或读取失败").await;
                    };
                    job.checkpoint_files+=n;
                    job.completed_roots+=1;
                    if !progress(pool,&job,job.checkpoint_files,"running","",speed(job.checkpoint_files),job.completed_roots).await? {return Ok(())}
                    break;
                }
                _=&mut deadline=>{
                    let n=job.checkpoint_files+*rx.borrow();
                    return policy.fail(pool,&job,n,"扫描超时").await;
                }
                _=tokio::time::sleep(Duration::from_secs(1))=>{
                    let n=job.checkpoint_files+*rx.borrow();
                    if !progress(pool,&job,n,"running","",speed(n),job.completed_roots).await? {return Ok(())}
                }
            }
        }
    }
    progress(
        pool,
        &job,
        job.checkpoint_files,
        "completed",
        "",
        0.0,
        job.completed_roots,
    )
    .await?;
    Ok(())
}
impl System {
    pub fn subscribe(&self, initial: Vec<Task>) -> connectrpc::ServiceStream<WatchTasksResponse> {
        let stream = WatchStream::from_changes(self.events.subscribe());
        Box::pin(
            tokio_stream::once(Some(initial))
                .chain(stream)
                .map(|snapshot| {
                    snapshot
                        .map(|tasks| WatchTasksResponse {
                            tasks,
                            ..Default::default()
                        })
                        .ok_or_else(|| offline(()))
                }),
        )
    }
    pub async fn worker(self: Arc<Self>, policy: RetryPolicy) {
        let mut checked = false;
        self.wake.notify_one();
        loop {
            tokio::select! {
             _=tokio::time::sleep(Duration::from_secs(10))=>{},
             _=self.wake.notified()=>{}
            }
            if !checked && let Some(pool) = self.pool.get() {
                if db::upgrade(pool).await.is_err() {
                    tracing::warn!("database check failed, will retry");
                    continue;
                }
                checked = true;
            }
            let Ok(pool) = self.ready().await else {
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
            while let Ok(permit) = self.scans.clone().try_acquire_owned() {
                let Ok(Some(job)) = claim_match(pool).await else {
                    break;
                };
                let system = self.clone();
                let pool = pool.clone();
                tokio::spawn(async move {
                    if run(&pool, job, &policy).await.is_err() {
                        tracing::warn!("scan interrupted, lease recovery pending");
                    }
                    drop(permit);
                    system.wake.notify_one();
                });
            }
        }
    }
    pub async fn broadcast(self: Arc<Self>) {
        loop {
            tokio::time::sleep(Duration::from_millis(700)).await;
            if self.events.receiver_count() == 0 {
                continue;
            }
            let next = async { list(self.conn().await?, "").await }.await.ok();
            self.events.send_if_modified(|snapshot| {
                if *snapshot == next {
                    return false;
                }
                *snapshot = next;
                true
            });
        }
    }
}
async fn claim_match(pool: &db::Db) -> Result<Option<Job>> {
    claim(db::connection(pool).await?).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retry_budget_is_bounded() {
        let policy = RetryPolicy {
            limit: 3,
            base: 1000,
        };
        assert_eq!(
            (0..4).map(|n| policy.delay(n)).collect::<Vec<_>>(),
            [Some(1000), Some(2000), Some(3600), None]
        );
        assert_eq!(RetryPolicy { limit: 0, base: 10 }.delay(0), None);
    }
    #[tokio::test]
    async fn slow_subscriber_only_retains_latest_snapshot() {
        let svc = System::new(None);
        let mut slow = svc.subscribe(vec![]);
        let mut fast = svc.subscribe(vec![]);
        slow.next().await.unwrap().unwrap();
        fast.next().await.unwrap().unwrap();
        for files in 1..=1000 {
            svc.events.send_replace(Some(vec![Task {
                files,
                ..Default::default()
            }]));
            assert_eq!(fast.next().await.unwrap().unwrap().tasks[0].files, files);
        }
        assert_eq!(slow.next().await.unwrap().unwrap().tasks[0].files, 1000);
    }
}
