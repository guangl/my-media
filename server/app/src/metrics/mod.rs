use crate::{db, playback, viewing::Data};
use diesel::connection::InstrumentationEvent;
use diesel::sql_query;
use serde_json::{Value, json};
use std::fmt::Write;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, Semaphore, SemaphorePermit};

pub(crate) mod events;
mod library;
pub(crate) mod report;
#[cfg(test)]
mod tests;

pub static STARTED: std::sync::LazyLock<chrono::DateTime<chrono::Utc>> =
    std::sync::LazyLock::new(chrono::Utc::now);
pub(crate) static RPC: AtomicU64 = AtomicU64::new(0);
pub(crate) static RPC_US: AtomicU64 = AtomicU64::new(0);
pub(crate) static MEDIA_BYTES: AtomicU64 = AtomicU64::new(0);
pub(crate) static HASHES: AtomicU64 = AtomicU64::new(0);
pub(crate) static TASK_STREAMS: AtomicU64 = AtomicU64::new(0);
pub static PROBES: AtomicU64 = AtomicU64::new(0);
pub static INGESTED: AtomicU64 = AtomicU64::new(0);
pub static SQL: AtomicU64 = AtomicU64::new(0);
pub static WAIT: AtomicU64 = AtomicU64::new(0);
pub static CHECKOUTS: AtomicU64 = AtomicU64::new(0);
pub static CLAIMS: AtomicU64 = AtomicU64::new(0);
pub static QUEUE_MS: AtomicU64 = AtomicU64::new(0);
static SLOW_SQL: AtomicU64 = AtomicU64::new(0);
pub fn instrument() -> impl FnMut(InstrumentationEvent<'_>) + Send + 'static {
    let mut started = None;
    move |e| match e {
        InstrumentationEvent::StartQuery { .. } => {
            SQL.fetch_add(1, Relaxed);
            started = Some(Instant::now());
        }
        InstrumentationEvent::FinishQuery { .. }
            if started
                .take()
                .is_some_and(|at| at.elapsed().as_micros() > 15_000) =>
        {
            SLOW_SQL.fetch_add(1, Relaxed);
        }
        _ => {}
    }
}

pub async fn render() -> String {
    let mut out = String::new();
    for (name, v) in [
        ("rpc_requests", &RPC),
        ("rpc_headers_microseconds", &RPC_US),
        ("playback_bytes", &MEDIA_BYTES),
        ("sql_queries", &SQL),
        ("sql_over_15ms", &SLOW_SQL),
        ("search_rebuilds", &crate::search::COMPLETED),
        ("indexed_searches", &crate::search::QUERIES),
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
        ("cache_bytes", crate::cache::SIZE.load(Relaxed)),
        (
            "search_rebuild_position",
            crate::search::PROGRESS.load(Relaxed),
        ),
        ("search_position", crate::search::POSITION.load(Relaxed)),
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

pub static CHILDREN: AtomicU64 = AtomicU64::new(0);
pub static ACTIVE: AtomicU64 = AtomicU64::new(0);
pub struct Counter(pub &'static AtomicU64);
impl Counter {
    pub fn enter(counter: &'static AtomicU64) -> Self {
        counter.fetch_add(1, Relaxed);
        Self(counter)
    }
}

impl Drop for Counter {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Relaxed);
    }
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

// Long decodes share two of four background slots. Acquire the narrower
// permit first so waiting analysis never takes capacity from ingest.
static BACKGROUND: Semaphore = Semaphore::const_new(4);
static ANALYSIS: Semaphore = Semaphore::const_new(2);

pub(crate) struct ChildSlot {
    _count: Counter,
    _slot: SemaphorePermit<'static>,
    _analysis: Option<SemaphorePermit<'static>>,
}

pub(crate) async fn background_child(analysis: bool) -> ChildSlot {
    let analysis = if analysis {
        Some(ANALYSIS.acquire().await.expect("static semaphore"))
    } else {
        None
    };
    let slot = BACKGROUND.acquire().await.expect("static semaphore");
    // Playback may have started while this tool waited for a slot.
    // Yield once here rather than repeatedly deferring a waiting child.
    playback::yield_to_playback().await;
    ChildSlot {
        _count: Counter::enter(&CHILDREN),
        _slot: slot,
        _analysis: analysis,
    }
}

pub async fn tool(program: &str, args: &[&str]) -> bool {
    let _guard = background_child(false).await;
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .env("VIPS_CONCURRENCY", "1")
        .kill_on_drop(true)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    matches!(tokio::time::timeout(std::time::Duration::from_secs(10),cmd.status()).await,Ok(Ok(s)) if s.success())
}

#[derive(Default)]
pub(crate) struct Diagnostics {
    vips: ToolCheck,
    ffmpeg: ToolCheck,
}

#[derive(Default)]
enum Availability {
    #[default]
    Unknown,
    Available,
    RetryAt(Instant),
}

#[derive(Default)]
struct ToolCheck(Mutex<Availability>);

impl ToolCheck {
    // Keep successful probes for the lifetime of this process. A cold
    // executable can miss its deadline, so coalesce retries per tool.
    async fn check(&self, probe: impl Future<Output = bool>) -> bool {
        let mut state = self.0.lock().await;
        match *state {
            Availability::Available => return true,
            Availability::RetryAt(deadline) if Instant::now() < deadline => return false,
            _ => {}
        }
        let ok = probe.await;
        *state = if ok {
            Availability::Available
        } else {
            Availability::RetryAt(Instant::now() + Duration::from_secs(30))
        };
        ok
    }
}

impl Diagnostics {
    pub(crate) async fn status(&self) -> String {
        let label = |ok| if ok { "可用" } else { "未检测到" };
        let (v, f) = tokio::join!(
            self.vips.check(tool("vips", &["--version"])),
            self.ffmpeg.check(tool("ffmpeg", &["-version"]))
        );
        format!("libvips {} · FFmpeg {}", label(v), label(f))
    }
}

/// Offline smoke test using only tools shipped in the release image.
pub async fn check_images() -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!("mymedia-check-{}", std::process::id()));
    tokio::fs::create_dir(&dir).await?;
    let result = async {
        for ext in ["png", "jpg"] {
            let input = dir.join(format!("input.{ext}")).display().to_string();
            let output = dir.join(format!("output-{ext}.webp")).display().to_string();
            if !tool("vips", &["black", &input, "320", "180", "--bands", "3"]).await
                || !tool(
                    "vips",
                    &["thumbnail", &input, &format!("{output}[Q=82]"), "160"],
                )
                .await
                || !tool("vips", &["avg", &output]).await
            {
                return Err(std::io::Error::other("libvips 编解码失败"));
            }
            for (field, expected) in [("width", "160"), ("height", "90")] {
                let _guard = Counter::enter(&CHILDREN);
                let info = tokio::time::timeout(
                    std::time::Duration::from_secs(5),
                    tokio::process::Command::new("vipsheader")
                        .args(["-f", field, &output])
                        .kill_on_drop(true)
                        .output(),
                )
                .await??;
                if !info.status.success()
                    || String::from_utf8_lossy(&info.stdout).trim() != expected
                {
                    return Err(std::io::Error::other("缩略图尺寸不符"));
                }
            }
            println!("{ext} -> WebP 160x90 OK");
        }
        Ok(())
    }
    .await;
    tokio::fs::remove_dir_all(dir).await?;
    result
}

pub(crate) async fn summary(c: &mut db::Conn) -> db::Result<Value> {
    let mut report = c
        .build_transaction()
        .read_only()
        .repeatable_read()
        .run::<_, diesel::result::Error, _>(async |c| {
            let data = diesel_async::RunQueryDsl::get_result::<Data>(
                sql_query(include_str!("summary.sql")),
                c,
            )
            .await?;
            Ok(async {
                let mut report: Value = serde_json::from_str(&data.data).map_err(db::offline)?;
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
    if let Some(providers) = report["providers"].as_array_mut() {
        for service in crate::services::managed_services() {
            let name = Value::String(service.provider);
            if !providers.contains(&name) {
                providers.push(name);
            }
        }
    }
    report["runtime"] = runtime().await;
    report["release"] = crate::updates::report();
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
        "cacheBytes": crate::cache::SIZE.load(Relaxed),
        "activeScans": ACTIVE.load(Relaxed),
        "version": env!("CARGO_PKG_VERSION"),
        "schema": db::CURRENT,
        "residentBytes": resident,
        "mediaBytes": MEDIA_BYTES.load(Relaxed),
        "disk": report::storage().await,
    })
}
