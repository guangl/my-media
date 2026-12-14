use diesel::connection::InstrumentationEvent;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
pub static SQL: AtomicU64 = AtomicU64::new(0);
pub static WAIT: AtomicU64 = AtomicU64::new(0);
pub static CHECKOUTS: AtomicU64 = AtomicU64::new(0);
pub static CLAIMS: AtomicU64 = AtomicU64::new(0);
pub static QUEUE_MS: AtomicU64 = AtomicU64::new(0);
pub fn instrument(e: InstrumentationEvent<'_>) {
    if matches!(e, InstrumentationEvent::StartQuery { .. }) {
        SQL.fetch_add(1, Relaxed);
    }
}
pub async fn render() -> String {
    let mut out = String::new();
    use std::fmt::Write;
    for (name, v) in [
        ("sql_queries", &SQL),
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
    out
}
