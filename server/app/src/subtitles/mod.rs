use crate::{
    System,
    db::{self, Result, invalid, offline},
    library, playback, scanner,
    shelf::uuid,
    viewing::Data,
};
use diesel::{
    sql_query,
    sql_types::{Bool, Text},
};
use diesel_async::RunQueryDsl;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{env, path::Path, sync::Arc, time::Duration};
use tokio::time::{sleep, timeout};

mod process;
mod providers;
mod srt;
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
pub(crate) async fn queue(c: &mut db::Conn, lib: &str, request: Request) -> Result<Value> {
    if !uuid(lib)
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
        .execute(c)
        .await
        .map_err(offline)?;
    if count == 0 {
        if request.review {
            return Err(invalid("没有符合条件的待核实影片，或任务已在排队"));
        }
        return Err(invalid(
            "没有可补全的文件。请先核实画面并确认缺中文，检查版本是否变化或已在排队",
        ));
    }
    Ok(json!({"queued":count}))
}

fn setting(key: &str) -> Option<String> {
    env::var(key).ok().filter(|s| !s.trim().is_empty())
}

pub(crate) async fn list(c: &mut db::Conn, lib: &str) -> Result<Value> {
    if !uuid(lib) {
        return Err(invalid("无效媒体库"));
    }
    let row=sql_query("SELECT coalesce(json_agg(r),'[]')::text data FROM (
        SELECT f.id,f.revision::text revision,f.path,j.review,j.status,j.stage,j.detail,j.attempt,j.updated,
        f.fingerprint<>j.version AS stale FROM mymedia.subtitle_job j JOIN mymedia.catalog f ON j.item_id=f.id
        WHERE f.library_id=$1::uuid AND NOT f.removed
        ORDER BY (j.status='running') DESC,j.updated DESC LIMIT 100) r")
        .bind::<Text,_>(lib).get_result::<Data>(c).await.map_err(offline)?;
    let jobs: Value = serde_json::from_str(&row.data).map_err(offline)?;
    Ok(json!({"jobs":jobs,
        "inbox":setting("MYMEDIA_SUBTITLE_INBOX").is_some(),
        "mirror":setting("MYMEDIA_SUBTITLE_MIRROR").is_some(),
        "translation":setting("MYMEDIA_TRANSLATION_URL").is_some() && setting("MYMEDIA_TRANSLATION_TOKEN").is_some(),
        "whisper":setting("MYMEDIA_WHISPER_MODEL").is_some()}))
}

type Work<T> = std::result::Result<T, &'static str>;
#[derive(Deserialize)]
struct Task {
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
            && scanner::same(&self.path, &self.version)
    }
    async fn stage(&self, pool: &db::Db, stage: &str) -> Work<()> {
        let n = sql_query(
            "UPDATE mymedia.subtitle_job SET updated=now(),stage=$2 WHERE lease=$1::uuid",
        )
        .bind::<Text, _>(&self.lease)
        .bind::<Text, _>(stage)
        .execute(&mut db::connection(pool).await.map_err(|_| "数据库暂不可用")?)
        .await
        .map_err(|_| "更新进度失败")?;
        if n != 1 {
            return Err("任务已失效");
        }
        Ok(())
    }
}

async fn tick(pool: &db::Db) -> Result<()> {
    if playback::active() {
        return Ok(());
    }
    let Some(row) = sql_query(include_str!("claim.sql"))
        .load::<Data>(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?
        .pop()
    else {
        return Ok(());
    };
    let task: Task = serde_json::from_str(&row.data).map_err(offline)?;
    let work = timeout(Duration::from_secs(7200), process::run(pool, &task));
    tokio::pin!(work);
    let (state, detail) = loop {
        tokio::select! {
            result=&mut work=>break match result {
                Ok(Ok(message))=>("done",message),
                Ok(Err(message))=>("failed",message.to_owned()),
                _=>("failed","处理超时".into()),
            },
            _=sleep(Duration::from_secs(3))=>{
                if playback::active() {break ("queued","播放中，空闲后重试".into())}
                if sql_query("UPDATE mymedia.subtitle_job SET updated=now() WHERE lease=$1::uuid")
                    .bind::<Text,_>(&task.lease).execute(&mut db::connection(pool).await?).await.map_err(offline)?==0 {return Ok(())}
            }
        }
    };
    sql_query("UPDATE mymedia.subtitle_job SET status=$2,detail=$3,updated=now(),lease=NULL WHERE lease=$1::uuid")
        .bind::<Text,_>(&task.lease).bind::<Text,_>(state).bind::<Text,_>(detail)
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    Ok(())
}

pub(crate) async fn worker(system: Arc<System>) {
    loop {
        sleep(Duration::from_secs(3)).await;
        if let Ok(pool) = system.ready().await
            && tick(pool).await.is_err()
        {
            tracing::warn!("subtitle queue unavailable")
        }
    }
}
