//! Process counters and database instrumentation. Reading them never triggers a query.
use diesel::connection::InstrumentationEvent;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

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
pub(crate) static SLOW_SQL: AtomicU64 = AtomicU64::new(0);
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

static PENDING: AtomicU64 = AtomicU64::new(0);

pub(crate) fn connection_failure() {
    PENDING.fetch_add(1, Relaxed);
}

// The scheduler owns the flush. A failed or cancelled write restores the count.
pub(crate) struct PendingFailures(u64);
impl PendingFailures {
    pub(crate) fn take() -> Self {
        Self(PENDING.swap(0, Relaxed))
    }
    pub(crate) fn count(&self) -> u64 {
        self.0
    }
    pub(crate) fn commit(mut self) {
        self.0 = 0;
    }
}

impl Drop for PendingFailures {
    fn drop(&mut self) {
        PENDING.fetch_add(self.0, Relaxed);
    }
}
