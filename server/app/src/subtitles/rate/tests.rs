use super::Limit;
use crate::subtitles::providers::UNAVAILABLE;
use axum::http::Response;
use reqwest::header;
use std::time::{Duration, Instant};

fn reply(status: u16, retry: &str) -> reqwest::Response {
    Response::builder()
        .status(status)
        .header(header::RETRY_AFTER, retry)
        .body("")
        .unwrap()
        .into()
}

#[tokio::test]
async fn paces_concurrent_requests_without_holding_a_lock_while_asleep() {
    let interval = Duration::from_millis(10);
    let site = Limit::new(interval);
    let started = Instant::now();
    let (a, b, c) = tokio::join!(site.permit(), site.permit(), site.permit());
    assert_eq!((a, b, c), (Ok(()), Ok(()), Ok(())));
    assert!(started.elapsed() >= interval * 2);
}

#[tokio::test]
async fn a_refusal_stops_only_its_own_site_and_never_shortens_a_previous_cooldown() {
    let site = Limit::new(Duration::from_secs(1));
    let independent = Limit::new(Duration::from_secs(1));
    for status in [200, 302, 404] {
        assert_eq!(site.check(&reply(status, "300")), Ok(()));
    }
    assert_eq!(site.permit().await, Ok(()));
    let start = Instant::now();
    assert_eq!(site.check(&reply(429, "999999")), Err(UNAVAILABLE));
    let blocked = site.next.lock().unwrap().unwrap();
    assert!(blocked >= start + Duration::from_secs(3600));
    assert!(blocked <= Instant::now() + Duration::from_secs(3600));
    assert_eq!(site.permit().await, Err(UNAVAILABLE));
    assert_eq!(independent.permit().await, Ok(()));
    for status in [401, 403, 503] {
        assert_eq!(site.check(&reply(status, "invalid")), Err(UNAVAILABLE));
        assert_eq!(site.next.lock().unwrap().unwrap(), blocked);
    }
    assert_eq!(independent.check(&reply(503, "1")), Err(UNAVAILABLE));
    assert!(independent.next.lock().unwrap().unwrap() >= start + Duration::from_secs(60));
}
