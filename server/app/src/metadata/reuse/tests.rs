use super::{api_error, digest, recent};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

#[tokio::test]
async fn shares_success_only_and_separates_inputs() {
    let key = digest(&[b"one", b"two"]);
    assert_ne!(key, digest(&[b"onet", b"wo"]));
    assert!(recent(key, async { Err(()) }).await.is_err());
    assert_eq!(
        recent(key, async { Ok::<_, ()>(Some("invalid".to_owned())) })
            .await
            .unwrap()
            .unwrap(),
        "invalid"
    );
    let count = AtomicUsize::new(0);
    let fetch = || async {
        count.fetch_add(1, Ordering::Relaxed);
        tokio::task::yield_now().await;
        Ok::<_, ()>(Some("{}".to_owned()))
    };
    let (a, b) = tokio::join!(recent(key, fetch()), recent(key, fetch()));
    assert_eq!(a.unwrap(), b.unwrap());
    assert_eq!(count.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn successful_http_responses_with_api_errors_do_not_poison_later_attempts() {
    for error in [
        json!({"error":{"code":"maxlag"}}),
        json!({"errors":[{"code":"ratelimited"}]}),
        json!({"success":false,"status_code":7}),
        json!({"status":503,"title":"Service unavailable"}),
    ] {
        let body = error.to_string();
        let key = digest(&[body.as_bytes()]);
        assert_eq!(
            recent(key, async { Ok::<_, ()>(Some(body.clone())) }).await,
            Ok(Some(body))
        );
        let valid = r#"{"results":[]}"#.to_owned();
        assert_eq!(
            recent(key, async { Ok::<_, ()>(Some(valid.clone())) }).await,
            Ok(Some(valid))
        );
        assert!(recent(key, async { Err(()) }).await.is_ok());
    }
    assert!(!api_error(
        &json!({"error":null,"errors":[],"status":"Released"})
    ));
    assert!(!api_error(&json!({"error":false,"results":[1]})));
    assert!(!api_error(
        &json!({"status":200,"episodes":[{"error":"demo"}]})
    ));
}

#[tokio::test]
async fn shares_temporary_negative_results_without_masking_other_inputs() {
    let key = digest(&[b"completion", b"no-response"]);
    assert_eq!(recent(key, async { Ok::<_, ()>(None) }).await, Ok(None));
    assert_eq!(recent(key, async { Err(()) }).await, Ok(None));
    let other = digest(&[b"completion", b"other"]);
    assert!(recent(other, async { Err(()) }).await.is_err());
}
