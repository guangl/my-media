use crate::infrastructure::db::{PooledConn, Result, invalid, offline};
use crate::mymedia::v1::{ManageTaskRequest, Task, WatchTasksResponse};
use crate::{infrastructure::db::Database, infrastructure::telemetry};
use diesel::sql_types::{Double, Integer, Text};
use diesel::{QueryableByName, sql_query};
use diesel_async::RunQueryDsl;
use diesel_async::{AsyncConnection, AsyncPgConnection};
use std::sync::Arc;
use std::time::Duration;
use tokio_stream::{StreamExt, wrappers::WatchStream};
pub use worker::RetryPolicy;
pub(crate) use worker::ScanQueue;

pub(crate) mod index;
mod worker;

#[derive(QueryableByName)]
struct Id {
    #[diesel(sql_type=Text)]
    id: String,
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

pub async fn list(mut c: PooledConn, id: &str) -> Result<Vec<Task>> {
    let rows = sql_query(
        "SELECT s.id::text, l.name AS library, s.status,s.files,s.reason,s.attempts,s.updated::text,s.trigger_kind,COALESCE(s.depends_on::text,'') AS depends_on,
        s.priority,s.completed_roots,cardinality(l.roots) AS total_roots,s.expected,s.speed,COALESCE(s.retry_at::text,'') AS retry_at
        FROM mymedia.scan s JOIN mymedia.library l ON l.id=s.library_id
        WHERE NOT l.retired AND ($1::text='' OR s.id=CAST(NULLIF($1::text,'') AS uuid))
        ORDER BY s.updated DESC,s.id LIMIT 100",
    )
    .bind::<Text, _>(id)
    .load::<TaskRow>(&mut *c)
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

pub async fn manage(mut c: PooledConn, r: ManageTaskRequest) -> Result<String> {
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
    let result=(*c).transaction::<_,diesel::result::Error,_>(async |conn|{
        let mut last=String::new();
        for id in ids {
            let query=match r.action.as_str(){
                "scan"=>"INSERT INTO mymedia.scan(library_id,priority,depends_on,trigger_kind)
                  SELECT id, $2,NULLIF($3,'')::uuid,'manual' FROM mymedia.library WHERE id=$1::uuid AND NOT retired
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
            "UPDATE mymedia.scan SET status='queued',attempts=0,retries=0,checkpoint_files=0,completed_roots=0,files=0,retry_at=NULL,reason='',updated=now() WHERE id=CAST($1::text AS uuid) AND status='failed' AND library_id IN (SELECT id FROM mymedia.library WHERE NOT retired) RETURNING id::text"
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

pub(crate) struct TaskFeed {
    events: tokio::sync::watch::Sender<Option<Vec<Task>>>,
}

impl Default for TaskFeed {
    fn default() -> Self {
        Self {
            events: tokio::sync::watch::channel(Some(vec![])).0,
        }
    }
}

impl TaskFeed {
    pub(crate) fn shutdown(&self) {
        self.events.send_replace(None);
    }

    pub fn subscribe(&self, initial: Vec<Task>) -> connectrpc::ServiceStream<WatchTasksResponse> {
        let active = telemetry::Counter::enter(&telemetry::TASK_STREAMS);
        let stream = WatchStream::from_changes(self.events.subscribe());
        Box::pin(
            tokio_stream::once(Some(initial))
                .chain(stream)
                .map(move |snapshot| {
                    let _keep_alive = &active;
                    snapshot
                        .map(|tasks| WatchTasksResponse {
                            tasks,
                            ..Default::default()
                        })
                        .ok_or_else(|| offline(()))
                }),
        )
    }

    pub async fn broadcast(self: Arc<Self>, database: Arc<Database>) {
        loop {
            tokio::time::sleep(Duration::from_millis(700)).await;
            if self.events.receiver_count() == 0 {
                continue;
            }
            let next = async { list(database.conn().await?, "").await }.await.ok();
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

#[cfg(test)]
#[path = "../../../../tests/app/tasks/jobs/tests.rs"]
mod tests;
