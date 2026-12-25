#[cfg(any(target_os = "linux", target_os = "macos"))]
use super::render;
use super::{linux_resident_bytes, runtime};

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
async fn overview_runtime_does_not_require_a_database_or_load_libraries() {
    let sample = runtime().await;
    assert!(sample["uptime"].is_i64());
    assert!(sample["activeScans"].is_u64());
    assert!(sample.get("disk").is_some());
    assert!(sample.get("libraries").is_none());
}
