use super::{Conn, Result, offline};
use diesel::{sql_query, sql_types::Integer};
use diesel_async::RunQueryDsl;

pub(crate) fn capacity(kind: &str, cpus: usize) -> i32 {
    match kind {
        "metadata" => cpus.clamp(1, 4) as i32,
        "file" => 1,
        "scan" => (cpus / 2).clamp(1, 4) as i32,
        _ => (cpus / 4).clamp(1, 4) as i32,
    }
}

pub(crate) fn cpus() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

// Recalculate at startup, preserving paused queues and playback policies.
pub(crate) async fn tune(c: &mut Conn) -> Result<()> {
    let count = cpus();
    sql_query(
        "WITH limits AS (
        SELECT kind, CASE kind WHEN 'metadata' THEN $1 WHEN 'file' THEN 1 ELSE $2 END AS target
        FROM mymedia.work_limit
    ), tuned AS (
        UPDATE mymedia.work_limit w SET slots=l.target, revision=revision+1 FROM limits l
        WHERE w.kind=l.kind AND w.slots>0 AND w.slots<>l.target
    ) UPDATE mymedia.settings SET scan_limit=$3 WHERE singleton AND scan_limit<>$3",
    )
    .bind::<Integer, _>(capacity("metadata", count))
    .bind::<Integer, _>(capacity("deep", count))
    .bind::<Integer, _>(capacity("scan", count))
    .execute(c)
    .await
    .map_err(offline)?;
    Ok(())
}
