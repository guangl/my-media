use super::fingerprint;
use crate::{
    db::{self, Result, invalid, offline},
    jobs::background,
    library, playback, scanner,
    viewing::Data,
};
use diesel::{
    sql_query,
    sql_types::{BigInt, Bool, Nullable, Text},
};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::{path::Path, time::Duration};
use tokio::time::{sleep, timeout};

pub(super) async fn enqueue(c: &mut db::Conn, id: &str, revision: i64) -> Result<Value> {
    queue(c, id, revision, false).await
}

pub(crate) async fn queue(
    c: &mut db::Conn,
    id: &str,
    revision: i64,
    automatic: bool,
) -> Result<Value> {
    let n = sql_query(include_str!("enqueue.sql"))
        .bind::<Text, _>(id)
        .bind::<BigInt, _>(revision)
        .bind::<Bool, _>(automatic)
        .execute(c)
        .await
        .map_err(offline)?;
    if n == 0 && !automatic {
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
    previous: Option<File>,
}

#[derive(Deserialize)]
struct File {
    id: String,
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

async fn compare(files: [&File; 2], completed: Option<&AtomicU64>) -> Option<Vec<Value>> {
    let [a, b] = files;
    if !files.iter().all(|f| f.valid()) {
        return None;
    }
    let mut candidates = Vec::new();
    for kind in ["op", "ed"] {
        let windows = files
            .iter()
            .map(|f| {
                let length = (f.duration / 2.).min(240.);
                let start = if kind == "op" {
                    0.
                } else {
                    f.duration - length
                };
                (start, length)
            })
            .collect::<Vec<_>>();
        let mut extracted = false;
        for visual in [false, true] {
            let mut samples = Vec::new();
            for (file, &(start, length)) in files.iter().zip(&windows) {
                let Some(sample) = fingerprint::samples(&file.path, start, length, visual).await
                else {
                    break;
                };
                samples.push(sample);
            }
            if samples.len() != 2 {
                continue;
            }
            extracted = true;
            if let Some((start, end, interrupted, theme)) = tokio::task::spawn_blocking(move || {
                if let Some((start, end)) = fingerprint::theme(&samples[0].1, &samples[1].1) {
                    Some((start, end, false, true))
                } else {
                    fingerprint::align(&samples[0].0, &samples[1].0, visual)
                        .map(|(start, end, manual)| (start, end, manual, false))
                }
            })
            .await
            .ok()?
                && end + windows[0].0 <= a.duration
                && end - start <= b.duration
            {
                let mut candidate =
                    json!({"kind":kind,"start":start+windows[0].0,"end":end+windows[0].0});
                if theme {
                    candidate["theme"] = json!(true);
                }
                if interrupted {
                    candidate["manualOnly"] = json!(true);
                }
                candidates.push(candidate);
                break;
            }
        }
        if !extracted {
            return None;
        }
        if let Some(counter) = completed {
            counter.fetch_add(2, Relaxed);
        }
    }
    files.iter().all(|f| f.valid()).then_some(candidates)
}

// Keep a single peer per result so a replaced file invalidates all its candidates.
// At a mid-season theme change the preceding episode may match better.
async fn analyze<'a>(task: &'a Task, completed: &AtomicU64) -> Option<(&'a File, Vec<Value>)> {
    let [current, next] = task.files.as_deref()? else {
        return None;
    };
    let primary = compare([current, next], Some(completed)).await?;
    if primary.len() < 2
        && let Some(previous) = &task.previous
        && let Some(other) = compare([current, previous], None).await
        && other.len() > primary.len()
    {
        return Some((previous, other));
    }
    Some((next, primary))
}

// Called by the deep-check worker only when idle. Both queues share the
// advisory lock and lease gate, including across multiple server instances.
pub(crate) async fn tick(pool: &db::Db) -> Result<()> {
    let rows = sql_query(include_str!("claim.sql"))
        .bind::<Bool, _>(playback::active())
        .load::<Data>(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
    let Some(row) = rows.into_iter().next() else {
        return Ok(());
    };
    let task: Task = serde_json::from_str(&row.data).map_err(offline)?;
    let completed = AtomicU64::new(0);
    let work = timeout(Duration::from_secs(300), analyze(&task, &completed));
    tokio::pin!(work);
    let (status, peer, candidates) = loop {
        tokio::select! {
            result=&mut work => break match result {
                Ok(Some((peer,candidates)))=>("done",Some(peer),candidates),
                _=>("failed",None,Vec::new()),
            },
            _=sleep(Duration::from_secs(2))=>{
                match background::heartbeat(pool,"segment",&task.lease,AtomicU64::load(&completed,Relaxed) as f64).await? {
                    None=>return Ok(()),
                    Some(false)=>break ("queued",None,Vec::new()),
                    Some(true)=>{}
                }
            }
        }
    };
    sql_query("UPDATE mymedia.segment_analysis SET status=$2,candidates=$3::jsonb,updated=now(),lease=NULL,
        peer_id=coalesce($4::uuid,peer_id),peer_version=coalesce($5,peer_version) WHERE lease=$1::uuid")
        .bind::<Text,_>(&task.lease).bind::<Text,_>(status).bind::<Text,_>(json!(candidates).to_string())
        .bind::<Nullable<Text>,_>(peer.map(|p| &p.id))
        .bind::<Nullable<Text>,_>(peer.map(|p| &p.version))
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    Ok(())
}
