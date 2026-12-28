//! Only the worker can check the current lease and await metadata collection.
use crate::{
    infrastructure::db::{self, ValueRow},
    subtitles::Task,
};
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use std::time::Duration;
use subtitle_core::{Work, discovery::archive::Metadata, providers::UNAVAILABLE};
use tokio::time::{Instant, sleep};

#[derive(Deserialize)]
struct Snapshot {
    metadata: Option<Metadata>,
    pending: Option<String>,
}

pub(in crate::subtitles) async fn identity(
    pool: &db::Db,
    task: &Task,
    wait: bool,
) -> Work<Option<Metadata>> {
    // Each read rechecks the lease, file identity and public library permissions.
    // The connection is returned to the pool before any delay or network request.
    poll_identity(wait, || current(pool, task)).await
}

async fn current(pool: &db::Db, task: &Task) -> Work<Option<Snapshot>> {
    let mut conn = db::connection(pool).await.map_err(|_| UNAVAILABLE)?;
    sql_query(db::subtitle_filters::render(include_str!("snapshot.sql")))
        .bind::<Text, _>(&task.lease)
        .bind::<Text, _>(&task.item_id)
        .bind::<Text, _>(&task.version)
        .bind::<Text, _>(&task.path)
        .bind::<Text, _>(&task.root)
        .bind::<Text, _>(&task.language)
        .bind::<Text, _>(&task.kind)
        .load::<ValueRow>(&mut *conn)
        .await
        .map_err(|_| UNAVAILABLE)?
        .pop()
        .map(|row| {
            let pending = row.data["pending"].as_str().map(str::to_owned);
            let metadata = subtitle_core::intake::identity(row.data)
                .map(serde_json::from_value)
                .transpose()
                .map_err(|_| UNAVAILABLE)?;
            Ok(Snapshot { metadata, pending })
        })
        .transpose()
}

async fn poll_identity<F: Future<Output = Work<Option<Snapshot>>>>(
    wait: bool,
    mut next: impl FnMut() -> F,
) -> Work<Option<Metadata>> {
    let start = Instant::now();
    while let Some(snapshot) = next().await? {
        if snapshot.metadata.is_some() || !wait {
            return Ok(snapshot.metadata);
        }
        let Some(delay) = wait_for(snapshot.pending.as_deref(), start.elapsed()) else {
            break;
        };
        sleep(delay).await;
    }
    Ok(None)
}

fn wait_for(pending: Option<&str>, elapsed: Duration) -> Option<Duration> {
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

#[cfg(test)]
#[path = "../../../../tests/app/subtitles/host/snapshot/tests.rs"]
mod tests;
