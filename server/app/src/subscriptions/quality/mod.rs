//! Bind every operation to the current catalogue file. Container mount points
//! may differ, so only the relative name and file identity cross the gateway.
use crate::{
    infrastructure::db::{self, Database, Db, ValueRow},
    infrastructure::resources,
    media,
};
use chrono::{Duration as Offset, Utc};
use diesel::{
    OptionalExtension, sql_query,
    sql_types::{Array, Text},
};
use diesel_async::RunQueryDsl;
use futures_util::{StreamExt, stream::FuturesUnordered};
use serde_json::{Value, json};
use std::{collections::HashSet, env, path::PathBuf, sync::Arc, time::Duration};
use tokio::{task::spawn_blocking, time::sleep};

#[cfg(test)]
#[path = "../../../../tests/app/subscriptions/quality/tests.rs"]
mod tests;

fn request(input: &Value, mut movie: Value) -> (Value, PathBuf) {
    let path = PathBuf::from(movie["path"].take().as_str().unwrap_or_default());
    let payload = json!({"_movie":movie,"op":input["op"],"tag":input["tag"].as_str()});
    (payload, path)
}

pub(crate) async fn bind(pool: &Db, input: &Value) -> Result<(Value, PathBuf), &'static str> {
    let missing = "请先匹配作品资料，并确认文件已入库、可播放";
    let id = input["itemId"].as_str().ok_or(missing)?;
    let mut conn = db::connection(pool).await.map_err(|_| UNAVAILABLE)?;
    let row = sql_query(crate::infrastructure::db::projection::render(include_str!(
        "movie.sql"
    )))
    .bind::<Text, _>(id)
    .get_result::<ValueRow>(&mut *conn)
    .await
    .optional()
    .map_err(|_| UNAVAILABLE)?
    .ok_or(missing)?;
    drop(conn);
    let mut movie = row.data;
    subscription_core::prepare_movie(&mut movie).ok_or(missing)?;
    let (payload, path) = request(input, movie);
    if matches!(input["op"].as_str(), Some("restore" | "advance")) && resources::in_use(&path) {
        return Err(BUSY);
    }
    let fp = payload["_movie"]["fingerprint"]
        .as_str()
        .ok_or(missing)?
        .to_owned();
    let file = path.clone();
    if !tokio::task::spawn_blocking(move || media::same(&file.to_string_lossy(), &fp))
        .await
        .map_err(|_| UNAVAILABLE)?
    {
        return Err("文件已变动，请等待媒体库重新扫描后再试");
    }
    Ok((payload, path))
}

const UNAVAILABLE: &str = "暂时无法核对媒体库，请稍后重试";
const BUSY: &str = "影片正在播放，请停止播放后再替换";

fn defer(id: &str, reason: &str) -> Value {
    json!({
        "op":"defer", "itemId":id, "busy":reason == BUSY,
        "unavailable":reason == UNAVAILABLE, "reason":reason
    })
}

struct Coordinator {
    owner: Arc<mymedia_acquisition::Acquisition>,
    monthly: bool,
}

impl Coordinator {
    async fn post(&self, body: Value) -> Option<Value> {
        let timeout = if body["op"] == "advance" {
            Duration::from_secs(7200)
        } else {
            Duration::from_secs(30)
        };
        super::execute(&self.owner, "quality", body, timeout)
            .await
            .ok()
    }

    async fn step(&self, database: &Database, pool: &Db) -> Option<u64> {
        // Start at 03:00 China time on the first. A service restart after
        // the deadline picks up the durable queue, even days later.
        let time = Utc::now() + Offset::hours(8 - 3);
        let month = self.monthly.then(|| time.format("%Y-%m").to_string());
        let mut plan = self
            .post(json!({"op":"plan","month":month,"transfers":true}))
            .await?;
        if plan["due"] == true {
            let mut conn = db::connection(pool).await.ok()?;
            let rows = sql_query(crate::infrastructure::db::projection::render(include_str!(
                "month.sql"
            )))
            .bind::<Array<Text>, _>(subscription_core::VIDEO_KINDS.as_slice())
            .load::<db::TextRow>(&mut *conn)
            .await
            .ok()?;
            drop(conn);
            let ids: Vec<_> = rows.into_iter().map(|row| row.data).collect();
            plan = self
                .post(json!({"op":"plan","month":month,"ids":ids,"transfers":true}))
                .await?;
        }
        let id = plan["itemId"].as_str()?;
        let input = json!({"itemId":id,"op":"advance"});
        let (mut payload, path) = match bind(pool, &input).await {
            Ok(bound) => bound,
            Err(reason) => {
                self.post(defer(id, reason)).await?;
                return Some(4);
            }
        };
        payload["transfers"] = json!(true);
        let result = self.post(payload).await?;
        if result["changed"] == true
            && let Some(changes) = database.wake.file_changes.get()
        {
            let _ = changes.try_send(path);
        }
        // Each transfer has its own persisted retry time. Other transfers
        // and pending submissions need not inherit that delay.
        Some(1)
    }

    async fn transfers(&self, database: &Database) {
        while !self.owner.stopping() {
            let delay = if let Some(pool) = database.configured() {
                self.step(database, pool).await
            } else {
                None
            };
            sleep(Duration::from_secs(delay.unwrap_or(3))).await;
        }
    }

    async fn review_one(&self, pool: &Db, id: String) -> String {
        let input = json!({"op":"advance","itemId":id});
        match bind(pool, &input).await {
            Ok((payload, _)) => {
                let owner = self.owner.clone();
                // Keep the slot until the blocking operation actually returns.
                // A timeout here would abandon a live worker and duplicate it.
                match spawn_blocking(move || owner.check_quality(&payload["_movie"])).await {
                    Ok(Ok(())) => {}
                    _ => {
                        tracing::warn!("画质复查未能保存，将稍后重试");
                        sleep(Duration::from_secs(5)).await;
                    }
                }
            }
            Err(reason) => {
                let mut body = defer(&id, reason);
                body["review"] = json!(true);
                if self.post(body).await.is_none() {
                    sleep(Duration::from_secs(2)).await;
                }
            }
        }
        id
    }

    async fn reviews(&self, database: &Database, limit: usize) {
        let mut tasks = FuturesUnordered::new();
        let mut busy = HashSet::new();
        let mut turn = 0;
        while !self.owner.stopping() {
            if let Some(pool) = database.configured() {
                let next = self.owner.quality_checks(&busy, limit - busy.len(), turn);
                for id in next {
                    if busy.insert(id.clone()) {
                        tasks.push(self.review_one(pool, id));
                        turn = (turn + 1) % 4;
                    }
                }
            }
            if tasks.is_empty() {
                sleep(Duration::from_secs(2)).await;
            } else {
                tokio::select! {
                    Some(id)=tasks.next()=>{busy.remove(&id);}
                    _=sleep(Duration::from_secs(2)), if busy.len()<limit=>{}
                }
            }
        }
    }
}

fn parallelism(input: Option<&str>) -> usize {
    input
        .and_then(|s| s.parse().ok())
        .unwrap_or(4usize)
        .clamp(1, 8)
}

pub(crate) async fn worker(database: Arc<Database>) {
    while super::host::pending() {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let Some(owner) = super::host::local() else {
        return;
    };
    let runner = Coordinator {
        owner: owner.clone(),
        monthly: env::var("MYMEDIA_QUALITY_MONTHLY").as_deref() == Ok("1"),
    };
    let limit = parallelism(env::var("MYMEDIA_QUALITY_CHECKS").ok().as_deref());
    tokio::join!(
        runner.transfers(&database),
        runner.reviews(&database, limit)
    );
}
