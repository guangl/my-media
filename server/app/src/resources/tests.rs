use super::{Availability, ToolCheck, background_child};
use std::time::{Duration, Instant};
use tokio::time::timeout;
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
