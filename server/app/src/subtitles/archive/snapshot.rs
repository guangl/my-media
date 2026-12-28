//! A subtitle job can be claimed before concurrent metadata collection starts.
//! Wait only for a missing identity on the last automatic public lookup.
use crate::{
    db::{self, TextRow},
    subtitles::{Task, providers::UNAVAILABLE},
};
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use std::time::{Duration, Instant};
use subtitle_core::Work;
use tokio::time::sleep;

#[derive(Deserialize)]
pub(super) struct Metadata {
    pub(super) kind: String,
    pub(super) provider: String,
    pub(super) external_id: String,
    pub(super) series: String,
    pub(super) original: String,
    pub(super) year: i32,
    pub(super) season: i32,
    pub(super) episode: i32,
    pub(super) guard: String,
}

#[derive(Deserialize)]
struct Snapshot {
    metadata: Option<Metadata>,
    pending: Option<String>,
}

async fn read(pool: &db::Db, t: &Task) -> Work<Option<Snapshot>> {
    let mut conn = db::connection(pool).await.map_err(|_| UNAVAILABLE)?;
    sql_query(include_str!("snapshot.sql"))
        .bind::<Text, _>(&t.lease)
        .bind::<Text, _>(&t.item_id)
        .bind::<Text, _>(&t.version)
        .bind::<Text, _>(&t.path)
        .bind::<Text, _>(&t.root)
        .bind::<Text, _>(&t.language)
        .bind::<Text, _>(&t.kind)
        .load::<TextRow>(&mut conn)
        .await
        .map_err(|_| UNAVAILABLE)?
        .pop()
        .map(|row| serde_json::from_str(&row.data).map_err(|_| UNAVAILABLE))
        .transpose()
}

pub(super) fn wait_for(pending: Option<&str>, elapsed: Duration) -> Option<Duration> {
    // A live claim lasts at most two minutes. A queued job may instead be
    // waiting for a schedule or user action, so allow only a short head start.
    let seconds = match pending {
        Some("running") => 120,
        Some("queued") => 6,
        _ => return None,
    };
    let left = Duration::from_secs(seconds).saturating_sub(elapsed);
    (!left.is_zero()).then_some(left.min(Duration::from_secs(1 + elapsed.as_secs().min(4))))
}

pub(super) async fn load(pool: &db::Db, t: &Task, wait: bool) -> Work<Option<Metadata>> {
    let start = Instant::now();
    while let Some(snapshot) = read(pool, t).await? {
        if snapshot.metadata.is_some() || !wait || !t.auto_fill {
            return Ok(snapshot.metadata);
        }
        let Some(delay) = wait_for(snapshot.pending.as_deref(), start.elapsed()) else {
            break;
        };
        // No connection or transaction is held across this wait. The regular
        // worker heartbeat still honours playback, cancellation and lease loss.
        sleep(delay).await;
    }
    Ok(None)
}
