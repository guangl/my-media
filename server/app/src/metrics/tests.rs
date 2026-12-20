#[cfg(any(target_os = "linux", target_os = "macos"))]
use super::render;
use super::{Availability, ToolCheck, background_child, linux_resident_bytes, runtime};
use std::time::{Duration, Instant};
use tokio::time::timeout;

#[test]
fn distinguishes_current_rss_from_peak_and_rejects_invalid_samples() {
    let status = "VmHWM:\t4096 kB\nVmRSS:\t  123 kB\nRssAnon: 100 kB\n";
    assert_eq!(linux_resident_bytes(status), Some(123 * 1024));
    for invalid in [
        "VmHWM: 4096 kB",
        "VmRSS: 42",
        "VmRSS: 42 MB",
        "VmRSS: -1 kB",
        "VmRSS: 18446744073709551615 kB",
    ] {
        assert_eq!(linux_resident_bytes(invalid), None);
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn renders_both_memory_gauges_without_a_database() {
    let body = render().await;
    for name in ["mymedia_resident_bytes", "mymedia_peak_resident_bytes"] {
        let prefix = format!("# TYPE {name} gauge\n{name} ");
        let value = body.split_once(&prefix).unwrap().1.lines().next().unwrap();
        assert!(value.parse::<u64>().unwrap() > 0);
    }
}

#[tokio::test]
async fn background_decoders_leave_room_for_probes_and_release_permits_on_cancel() {
    let first = background_child(true).await;
    let second = background_child(true).await;
    let wait = Duration::from_millis(20);
    assert!(timeout(wait, background_child(true)).await.is_err());
    let third = timeout(wait, background_child(false)).await.unwrap();
    let fourth = timeout(wait, background_child(false)).await.unwrap();
    assert!(timeout(wait, background_child(false)).await.is_err());
    drop((first, second, third, fourth));
    let _again = timeout(wait, background_child(true)).await.unwrap();
}

#[tokio::test]
async fn retries_cold_tool_once_after_cooldown_and_keeps_success() {
    let check = ToolCheck::default();
    assert!(!check.check(async { false }).await);
    assert!(!check.check(async { panic!("premature retry") }).await);
    *check.0.lock().await = Availability::RetryAt(Instant::now());
    let (first, second) = tokio::join!(
        biased;
        check.check(async {
            tokio::task::yield_now().await;
            true
        }),
        check.check(async { panic!("duplicate retry") })
    );
    assert!(first && second);
    assert!(
        check
            .check(async { panic!("rechecking a known tool") })
            .await
    );
}

#[tokio::test]
async fn overview_runtime_does_not_require_a_database_or_load_libraries() {
    let sample = runtime().await;
    assert!(sample["uptime"].is_i64());
    assert!(sample["activeScans"].is_u64());
    assert!(sample.get("disk").is_some());
    assert!(sample.get("libraries").is_none());
}
