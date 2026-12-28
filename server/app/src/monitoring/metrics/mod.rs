use crate::infrastructure::telemetry::{
    ACTIVE, CHECKOUTS, CHILDREN, CLAIMS, HASHES, INGESTED, MEDIA_BYTES, PROBES, QUEUE_MS, RPC,
    RPC_US, SLOW_SQL, SQL, STARTED, TASK_STREAMS, WAIT,
};
use crate::{infrastructure::db, infrastructure::db::ValueRow};
use diesel::sql_query;
use serde_json::{Value, json};
use std::fmt::Write;
use std::sync::atomic::Ordering::Relaxed;

pub(crate) mod events;
mod library;
pub(crate) mod report;
#[cfg(test)]
#[path = "../../../../tests/app/monitoring/metrics/tests.rs"]
mod tests;

pub async fn render() -> String {
    let mut out = String::new();
    for (name, v) in [
        ("rpc_requests", &RPC),
        ("rpc_headers_microseconds", &RPC_US),
        ("playback_bytes", &MEDIA_BYTES),
        ("sql_queries", &SQL),
        ("sql_over_15ms", &SLOW_SQL),
        ("search_rebuilds", &crate::library::search::COMPLETED),
        ("indexed_searches", &crate::library::search::QUERIES),
        ("file_probes", &PROBES),
        ("file_hashes", &HASHES),
        ("files_ingested", &INGESTED),
        ("pool_wait_microseconds", &WAIT),
        ("pool_checkouts", &CHECKOUTS),
        ("scans_claimed", &CLAIMS),
        ("queue_wait_milliseconds", &QUEUE_MS),
    ] {
        let _ = writeln!(
            out,
            "# TYPE mymedia_{name}_total counter\nmymedia_{name}_total {}",
            v.load(Relaxed)
        );
    }
    let resident = resident_bytes().await;
    let (cpu, peak) = usage();
    let _ = writeln!(
        out,
        "# TYPE mymedia_cpu_seconds_total counter\nmymedia_cpu_seconds_total {cpu}"
    );
    for (name, value) in [
        ("peak_resident_bytes", peak),
        ("subprocesses", CHILDREN.load(Relaxed)),
        ("active_scans", ACTIVE.load(Relaxed)),
        ("task_streams", TASK_STREAMS.load(Relaxed)),
        (
            "cache_bytes",
            crate::infrastructure::cache::SIZE.load(Relaxed),
        ),
        (
            "search_rebuild_position",
            crate::library::search::PROGRESS.load(Relaxed),
        ),
        (
            "search_position",
            crate::library::search::POSITION.load(Relaxed),
        ),
    ] {
        let _ = writeln!(out, "# TYPE mymedia_{name} gauge\nmymedia_{name} {value}");
    }
    // A missing process sample must not suppress the other metrics or
    // produce a false drop to zero in the dashboard.
    if let Some(bytes) = resident {
        let _ = writeln!(
            out,
            "# TYPE mymedia_resident_bytes gauge\nmymedia_resident_bytes {bytes}"
        );
    }
    out
}

#[cfg(any(target_os = "linux", test))]
fn linux_resident_bytes(status: &str) -> Option<u64> {
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))?;
    let mut fields = line.split_whitespace();
    let kib = fields.next()?.parse::<u64>().ok()?;
    if fields.next()? != "kB" || fields.next().is_some() {
        return None;
    }
    kib.checked_mul(1024)
}

#[cfg(target_os = "linux")]
async fn resident_bytes() -> Option<u64> {
    let status = tokio::time::timeout(
        std::time::Duration::from_millis(100),
        tokio::fs::read_to_string("/proc/self/status"),
    )
    .await
    .ok()?
    .ok()?;
    linux_resident_bytes(&status)
}

#[cfg(target_os = "macos")]
async fn resident_bytes() -> Option<u64> {
    let mut info = std::mem::MaybeUninit::<libc::proc_taskinfo>::uninit();
    let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
    // SAFETY: PROC_PIDTASKINFO writes into a matching buffer. Read the result
    // only when the kernel reports a complete structure.
    unsafe {
        let read = libc::proc_pidinfo(
            libc::getpid(),
            libc::PROC_PIDTASKINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        );
        (read == size).then(|| info.assume_init().pti_resident_size)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
async fn resident_bytes() -> Option<u64> {
    None
}

fn usage() -> (f64, u64) {
    // getrusage returns KiB on Linux and bytes on Darwin.
    let mut value = std::mem::MaybeUninit::<libc::rusage>::uninit();
    // SAFETY: the OS initializes the supplied structure on success.
    let r = unsafe {
        if libc::getrusage(libc::RUSAGE_SELF, value.as_mut_ptr()) != 0 {
            return (0.0, 0);
        }
        value.assume_init()
    };
    let time = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1_000_000.;
    (
        time(r.ru_utime) + time(r.ru_stime),
        r.ru_maxrss as u64 * if cfg!(target_os = "linux") { 1024 } else { 1 },
    )
}

pub(crate) async fn summary(c: &mut db::Conn) -> db::Result<Value> {
    let mut report = c
        .build_transaction()
        .read_only()
        .repeatable_read()
        .run::<_, diesel::result::Error, _>(async |c| {
            let counts = diesel_async::RunQueryDsl::get_result::<ValueRow>(sql_query(
               "WITH work AS (
                  SELECT status,updated FROM mymedia.subtitle_job
                  UNION ALL SELECT status,updated FROM mymedia.deep_check
                  UNION ALL SELECT status,updated FROM mymedia.segment_analysis
                  UNION ALL SELECT status,updated FROM mymedia.file_plan WHERE status<>'preview'
                )
                SELECT count(*) FILTER(WHERE status='queued') AS waiting,
                       count(*) FILTER(WHERE status='running') AS running,
                       count(*) FILTER(WHERE status IN ('failed','interrupted','stopped') AND updated>now()-interval '24 hours') AS failed
                FROM work"),c).await?;
            let mut report = diesel_async::RunQueryDsl::get_result::<ValueRow>(sql_query(
                "SELECT pg_database_size(current_database()) AS \"databaseBytes\",
                 count(*) FILTER(WHERE status='queued') AS waiting,
                 count(*) FILTER(WHERE status='failed' AND updated>now()-interval '24 hours') AS \"failedScans\"
                 FROM mymedia.scan"),c).await?.data;
            report["background"]=counts.data;
            report["libraries"]=ValueRow::all(c,include_str!("summary.sql")).await?;
            report["upgrades"]=ValueRow::all(c,"SELECT id,previous,target,build,started,finished FROM mymedia.upgrade_log ORDER BY id DESC").await?;
            report["alerts"]=ValueRow::all(c,"SELECT id,created,category,message FROM mymedia.event_log WHERE warning AND created>now()-interval '24 hours' ORDER BY created DESC LIMIT 6").await?;
            report["latest"]=ValueRow::all(c,"SELECT coalesce(nullif(meta_title,''),series) AS title,added_at FROM mymedia.catalog_item WHERE NOT removed ORDER BY added_at DESC,id LIMIT 6").await?;
            Ok(async {
                if let Some(rows) = report["libraries"].as_array_mut() {
                    for row in rows {
                        library::fill(c, row).await?;
                    }
                }
                Ok::<_, connectrpc::ConnectError>(report)
            }
            .await)
        })
        .await
        .map_err(db::offline)??;
    report["providers"] = Value::Array(
        crate::infrastructure::services::managed_services()
            .map(|service| Value::String(service.provider))
            .collect(),
    );
    report["runtime"] = runtime().await;
    report["release"] = crate::monitoring::updates::report();
    Ok(report)
}

// The overview polls process and volume counters without aggregating the catalog.
pub(crate) async fn runtime() -> Value {
    let resident = resident_bytes().await;
    let (cpu, peak) = usage();
    json!({
        "started": STARTED.to_rfc3339(),
        "uptime": (chrono::Utc::now() - *STARTED).num_seconds(),
        "cpuSeconds": cpu,
        "peakBytes": peak,
        "children": CHILDREN.load(Relaxed),
        "cacheBytes": crate::infrastructure::cache::SIZE.load(Relaxed),
        "activeScans": ACTIVE.load(Relaxed),
        "version": env!("CARGO_PKG_VERSION"),
        "schema": db::CURRENT,
        "residentBytes": resident,
        "mediaBytes": MEDIA_BYTES.load(Relaxed),
        "disk": report::storage().await,
    })
}
