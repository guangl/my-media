use super::audio;
use crate::{
    db::{self, Result, invalid, offline},
    library, playback, scanner,
    viewing::Data,
};
use diesel::{
    sql_query,
    sql_types::{BigInt, Text},
};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio::time::{sleep, timeout};

pub(super) async fn enqueue(c: &mut db::Conn, id: &str, revision: i64) -> Result<Value> {
    let n = sql_query(include_str!("enqueue.sql"))
        .bind::<Text, _>(id)
        .bind::<BigInt, _>(revision)
        .execute(c)
        .await
        .map_err(offline)?;
    if n == 0 {
        return Err(invalid(
            "需要本季至少两集可用文件，请检查是否已排队或文件已变化",
        ));
    }
    Ok(json!({"applied":n,"skipped":0}))
}

#[derive(Deserialize)]
struct Task {
    lease: String,
    files: Option<Vec<File>>,
}

#[derive(Deserialize)]
struct File {
    root: String,
    path: String,
    version: String,
    duration: f64,
}
impl File {
    fn valid(&self) -> bool {
        self.duration.is_finite()
            && self.duration > 0.
            && library::check_root(&self.root)
                .is_some_and(|root| Path::new(&self.path).starts_with(root))
            && scanner::same(&self.path, &self.version)
    }
}

async fn analyze(files: &[File]) -> Option<Vec<Value>> {
    let [a, b] = files else { return None };
    if !files.iter().all(File::valid) {
        return None;
    }
    let mut candidates = Vec::new();
    for kind in ["op", "ed"] {
        let mut samples = Vec::new();
        let mut offsets = Vec::new();
        for f in files {
            let length = (f.duration / 2.).min(240.);
            let start = if kind == "op" {
                0.
            } else {
                f.duration - length
            };
            offsets.push(start);
            samples.push(audio::extract(&f.path, start, length).await?);
        }
        if let Some((start, end)) =
            tokio::task::spawn_blocking(move || audio::align(&samples[0], &samples[1]))
                .await
                .ok()?
            && end + offsets[0] <= a.duration
            && end + offsets[1] <= b.duration
        {
            candidates.push(json!({"kind":kind,"start":start+offsets[0],"end":end+offsets[0]}));
        }
    }
    files.iter().all(File::valid).then_some(candidates)
}

// Called by the deep-check worker only when idle. Both queues share the
// advisory lock and lease gate, including across multiple server instances.
pub(crate) async fn tick(pool: &db::Db) -> Result<()> {
    let rows = sql_query(include_str!("claim.sql"))
        .load::<Data>(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
    let Some(row) = rows.into_iter().next() else {
        return Ok(());
    };
    let task: Task = serde_json::from_str(&row.data).map_err(offline)?;
    let work = timeout(
        Duration::from_secs(300),
        analyze(task.files.as_deref().unwrap_or_default()),
    );
    tokio::pin!(work);
    let (status, candidates) = loop {
        tokio::select! {
            result=&mut work => break match result {
                Ok(Some(candidates))=>("done",candidates),
                _=>("failed",Vec::new()),
            },
            _=sleep(Duration::from_secs(2))=>{
                if playback::active() {break ("queued",Vec::new())}
                if sql_query("UPDATE mymedia.segment_analysis SET updated=now() WHERE lease=$1::uuid")
                    .bind::<Text,_>(&task.lease).execute(&mut db::connection(pool).await?).await.map_err(offline)?==0 {return Ok(())}
            }
        }
    };
    sql_query("UPDATE mymedia.segment_analysis SET status=$2,candidates=$3::jsonb,updated=now(),lease=NULL WHERE lease=$1::uuid")
        .bind::<Text,_>(task.lease).bind::<Text,_>(status).bind::<Text,_>(json!(candidates).to_string())
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    Ok(())
}
