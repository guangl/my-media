//! Bind every operation to the current catalogue file. Container mount points
//! may differ, so only the relative name and file identity cross the gateway.
use crate::{
    infrastructure::db::{self, Database, Db, ValueRow},
    infrastructure::resources,
    media,
};
use chrono::{Duration as Offset, Utc};
use diesel::{
    sql_query,
    sql_types::{Array, Text},
};
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};
use std::{env, path::PathBuf, sync::Arc, time::Duration};
use tokio::time::sleep;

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
    let mut conn = db::connection(pool).await.map_err(|_| missing)?;
    let row = sql_query(crate::infrastructure::db::projection::render(include_str!(
        "movie.sql"
    )))
    .bind::<Text, _>(id)
    .get_result::<ValueRow>(&mut *conn)
    .await
    .map_err(|_| missing)?;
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
        .unwrap_or(false)
    {
        return Err("文件已变动，请等待媒体库重新扫描后再试");
    }
    Ok((payload, path))
}

const BUSY: &str = "影片正在播放，请停止播放后再替换";

struct Coordinator {
    url: String,
    token: String,
    monthly: bool,
}

impl Coordinator {
    async fn post(&self, body: Value) -> Option<Value> {
        let timeout = if body["op"] == "advance" {
            Duration::from_secs(7200)
        } else {
            Duration::from_secs(30)
        };
        let reply = super::execute(&self.url, &self.token, "quality", &body, timeout)
            .await
            .ok()?;
        serde_json::from_str(&reply).ok()
    }

    async fn step(&self, database: &Database, pool: &Db) -> Option<u64> {
        // Start at 03:00 China time on the first. A service restart after
        // the deadline picks up the durable queue, even days later.
        let time = Utc::now() + Offset::hours(8 - 3);
        let month = self.monthly.then(|| time.format("%Y-%m").to_string());
        let mut plan = self.post(json!({"op":"plan","month":month})).await?;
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
                .post(json!({"op":"plan","month":month,"ids":ids}))
                .await?;
        }
        let id = plan["itemId"].as_str()?;
        let input = json!({"itemId":id,"op":"advance"});
        let (payload, path) = match bind(pool, &input).await {
            Ok(bound) => bound,
            Err(reason) => {
                self.post(json!({"op":"defer","itemId":id,"busy":reason==BUSY}))
                    .await?;
                return Some(4);
            }
        };
        let result = self.post(payload).await?;
        if result["changed"] == true
            && let Some(changes) = database.wake.file_changes.get()
        {
            let _ = changes.try_send(path);
        }
        Some(if result["waiting"] == true { 30 } else { 5 })
    }
}

pub(crate) async fn worker(database: Arc<Database>) {
    let (Ok(url), Ok(token)) = (
        env::var("MYMEDIA_SUBSCRIPTIONS_URL"),
        env::var("MYMEDIA_SUBSCRIPTIONS_TOKEN"),
    ) else {
        return;
    };
    if token.len() < 16 {
        return;
    }
    let runner = Coordinator {
        url,
        token,
        monthly: env::var("MYMEDIA_QUALITY_MONTHLY").as_deref() == Ok("1"),
    };
    loop {
        let delay = if let Some(pool) = database.configured() {
            runner.step(&database, pool).await
        } else {
            None
        };
        sleep(Duration::from_secs(delay.unwrap_or(10))).await;
    }
}
