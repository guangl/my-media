use super::{digest, recent};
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
async fn shares_temporary_negative_results_without_masking_other_inputs() {
    let key = digest(&[b"completion", b"no-response"]);
    assert_eq!(recent(key, async { Ok::<_, ()>(None) }).await, Ok(None));
    assert_eq!(recent(key, async { Err(()) }).await, Ok(None));
    let other = digest(&[b"completion", b"other"]);
    assert!(recent(other, async { Err(()) }).await.is_err());
}
