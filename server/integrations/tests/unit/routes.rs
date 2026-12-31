use super::{allowed, destination, novels, valid_token};
use axum::http::Method;

#[test]
fn restricts_methods_and_task_ids() {
    assert!(destination("unknown", "").is_err());
    for path in [
        "qb/api/v2/torrents/info",
        "xunlei/v1/tasks/job-123",
        "release",
    ] {
        assert!(allowed(&Method::GET, path));
        assert!(!allowed(&Method::POST, path));
    }
    for path in [
        "qb/api/v2/app/shutdown",
        "protection/api/v2/torrents/add",
        "xunlei/v1/tasks/../pause",
        "xunlei/v1/tasks/a%2fb/pause",
        "https://example.com",
    ] {
        assert!(!allowed(&Method::POST, path));
    }
    assert!(allowed(&Method::POST, "xunlei/v1/tasks/task_7/resume"));
    assert!(allowed(&Method::POST, "qb/api/v2/torrents/filePrio"));
}

#[test]
fn rejects_missing_tokens_whitespace_and_long_ids() {
    assert!(!valid_token("short"));
    assert!(!valid_token("abcdefghijklmnop "));
    assert!(valid_token("abcdefghijklmnop"));
    assert!(!allowed(
        &Method::GET,
        &format!("xunlei/v1/tasks/{}", "a".repeat(129))
    ));
}

#[test]
fn novel_urls_are_limited_to_configured_origins() {
    assert!(!allowed(&Method::POST, "novel"));
    let origins = "https://books.example, https://second.example:8443";
    assert!(novels::target("https://second.example:8443/series?id=1", origins).is_ok());
    for address in [
        "broken",
        "file:///tmp/test",
        "https://user@books.example",
        "https://:secret@books.example",
        "https://books.example/#bad",
        "https://books.example.other",
        "https://books.example:8888",
    ] {
        assert!(novels::target(address, origins).is_err());
    }
}

#[test]
fn serve_loopback() {
    if std::env::var_os("MYMEDIA_TEST_SERVE_ADAPTER").is_some() {
        super::main()
    }
}
