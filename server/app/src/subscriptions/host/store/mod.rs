//! A dedicated, pinned PostgreSQL session fences the only active scheduler.
//! Checkpoints use the same session, never a pooled connection. The revision
//! also rejects stale snapshots after ambiguous commit acknowledgements.
use crate::infrastructure::db::{self, Conn, Database, ValueRow};
use diesel::{QueryResult, result::Error, sql_query, sql_types::BigInt};
use diesel_async::{AsyncConnection, RunQueryDsl, SimpleAsyncConnection};
use mymedia_acquisition::{PROGRESS_CHANGED, Persist};
use serde_json::Value;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{runtime::Handle, time::timeout};
use write::Delta;

mod layout;
mod models;
mod read;
mod switch;
mod write;

const UNAVAILABLE: &str = "订阅数据库不可用，请检查数据库连接和迁移版本";
const CONFLICT: &str = "订阅调度已由其他进程持有";
const FAILED: &str = "订阅事务提交失败，已停止写入，请检查数据库后重启主服务";

pub(super) struct Session {
    conn: Conn,
    revision: i64,
    stopped: bool,
}

impl Session {
    async fn commit(&mut self, old: Option<&Value>, state: &Value) -> QueryResult<()> {
        let rev = self.revision;
        let delta = Delta::between(if rev == 0 { None } else { old }, state);
        self.conn
            .transaction::<_, Error, _>(async |c| {
                let n = if rev == 0 {
                    sql_query("INSERT INTO mymedia.acquisition_state(revision) VALUES(1)")
                        .execute(c)
                        .await?
                } else {
                    sql_query(
                        "UPDATE mymedia.acquisition_state SET revision=revision+1,changed_at=now()
                    WHERE singleton AND revision=$1",
                    )
                    .bind::<BigInt, _>(rev)
                    .execute(c)
                    .await?
                };
                if n != 1 {
                    return Err(Error::RollbackTransaction);
                }
                switch::transition(c, old, state).await?;
                delta.apply(c).await?;
                // Verify the first import before the marker becomes visible.
                if rev == 0 && read::load(c).await? != *state {
                    return Err(Error::RollbackTransaction);
                }
                Ok(())
            })
            .await?;
        self.revision += 1;
        Ok(())
    }
}

pub(super) type Lease = Arc<Mutex<Session>>;

pub(super) fn healthy(lease: &Lease, runtime: &Handle) -> bool {
    let Ok(mut s) = lease.try_lock() else {
        return !lease.is_poisoned();
    };
    if s.stopped {
        return false;
    }
    if !matches!(runtime.block_on(timeout_check(&mut s.conn)), Ok(Ok(()))) {
        s.stopped = true;
    }
    !s.stopped
}

async fn timeout_check(c: &mut Conn) -> Result<QueryResult<()>, tokio::time::error::Elapsed> {
    timeout(Duration::from_secs(5), c.batch_execute("SELECT 1")).await
}

pub(super) async fn open(
    database: &Database,
    runtime: Handle,
    upgrade: bool,
) -> Result<(Option<Value>, Box<Persist>, Lease), &'static str> {
    let mut c = database.dedicated().await.map_err(|_| UNAVAILABLE)?;
    if !upgrade {
        db::require_current(&mut c).await.map_err(|_| UNAVAILABLE)?;
    } else if db::upgrade_existing(&mut c)
        .await
        .map_err(|_| UNAVAILABLE)?
        != db::CURRENT
    {
        return Err(UNAVAILABLE);
    }
    let lock = sql_query("SELECT pg_try_advisory_lock(484917341) AS acquired")
        .get_result::<ValueRow>(&mut c)
        .await
        .map_err(|_| UNAVAILABLE)?;
    if lock.data["acquired"] != true {
        return Err(CONFLICT);
    }
    c.batch_execute("SET lock_timeout='5s';SET statement_timeout='30s'")
        .await
        .map_err(|_| UNAVAILABLE)?;
    let (revision, stored) = c
        .build_transaction()
        .read_only()
        .repeatable_read()
        .run::<_, Error, _>(async |c| {
            let rows = sql_query("SELECT revision FROM mymedia.acquisition_state WHERE singleton")
                .load::<ValueRow>(c)
                .await?;
            match rows.first() {
                Some(row) => Ok((
                    row.data["revision"]
                        .as_i64()
                        .ok_or(Error::RollbackTransaction)?,
                    Some(read::load(c).await?),
                )),
                None => Ok((0, None)),
            }
        })
        .await
        .map_err(|_| "无法载入订阅记录，已禁止回退旧文件")?;
    let lease = Arc::new(Mutex::new(Session {
        conn: c,
        revision,
        stopped: false,
    }));
    let writer = lease.clone();
    let save = move |before: Option<&Value>, state: &Value| {
        let mut session = writer.lock().map_err(|_| FAILED)?;
        if session.stopped {
            return Err(FAILED);
        }
        let result = runtime.block_on(async {
            timeout(Duration::from_secs(90), session.commit(before, state)).await
        });
        if matches!(result, Ok(Err(Error::NotFound))) && state["_switching"].is_object() {
            return Err(PROGRESS_CHANGED);
        }
        if !matches!(result, Ok(Ok(()))) {
            // Never retry an ambiguous commit using the previous in-memory revision.
            session.stopped = true;
            tracing::error!("{}", FAILED);
            return Err(FAILED);
        }
        Ok(())
    };
    Ok((stored, Box::new(save), lease))
}
