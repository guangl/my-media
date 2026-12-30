#[cfg(any(target_os = "linux", target_os = "macos"))]
use super::render;
use super::{events, linux_resident_bytes, runtime};
use crate::infrastructure::{db, telemetry};
use serde_json::json;
use std::env;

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

#[tokio::test]
#[ignore = "requires a disposable mymedia_test database"]
async fn records_database_recovery_once_and_rejects_invalid_log_queries() {
    let url = env::var("MYMEDIA_TEST_DATABASE_URL").unwrap();
    assert!(url.rsplit('/').next().unwrap().starts_with("mymedia_test"));
    let pool = db::pool(url);
    let mut conn = db::connection(&pool).await.unwrap();
    for value in [
        json!({"q":"a".repeat(513)}),
        json!({"before":-1}),
        json!({"category":"x".repeat(25)}),
    ] {
        let query = serde_json::from_value(value).unwrap();
        assert!(events::read(&mut conn, &query).await.is_err());
    }
    telemetry::connection_failure();
    telemetry::connection_failure();
    events::trim(&mut conn).await.unwrap();
    events::trim(&mut conn).await.unwrap();
    let query =
        serde_json::from_value(json!({"category":"database","q":"已恢复连接","warnings":true}))
            .unwrap();
    let results = events::read(&mut conn, &query).await.unwrap();
    let rows = results["events"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0]["message"].as_str().unwrap().contains("2 次"));
}
