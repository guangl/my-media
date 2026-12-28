use super::{Snapshot, poll_identity, wait_for};
use serde_json::json;
use std::{future::ready, time::Duration};
use subtitle_core::providers::UNAVAILABLE;

fn pending(state: &str) -> Snapshot {
    Snapshot {
        metadata: None,
        pending: Some(state.into()),
    }
}

#[test]
fn only_waits_for_pending_metadata_within_its_budget() {
    assert!(wait_for(None, Duration::ZERO).is_none());
    assert!(wait_for(Some("failed"), Duration::ZERO).is_none());
    assert!(wait_for(Some("queued"), Duration::from_secs(6)).is_none());
    assert_eq!(
        wait_for(Some("queued"), Duration::from_secs(5)),
        Some(Duration::from_secs(1))
    );
    assert!(wait_for(Some("running"), Duration::from_secs(120)).is_none());
    assert_eq!(
        wait_for(Some("running"), Duration::from_secs(22)),
        Some(Duration::from_secs(5))
    );
}

#[tokio::test]
async fn reads_once_without_a_wait_budget_and_propagates_failures() {
    for (wait, state) in [(false, "queued"), (false, "running"), (true, "held")] {
        let mut row = Some(pending(state));
        let result = poll_identity(wait, || ready(Ok(Some(row.take().unwrap())))).await;
        assert!(result.unwrap().is_none());
    }
    assert!(
        poll_identity(true, || ready(Ok(None)))
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        poll_identity(true, || ready(Err(UNAVAILABLE))).await.err(),
        Some(UNAVAILABLE)
    );
}

#[tokio::test]
async fn refreshes_a_pending_identity_and_stops_when_the_lease_disappears() {
    let verified: Snapshot = serde_json::from_value(json!({"metadata":{
        "kind":"movie","provider":"wikidata","external_id":"Q123","series":"Blue Bird",
        "original":"","season":0,"episode":0,"year":1985,"guard":"current"
    }}))
    .unwrap();
    let mut available = [Some(pending("queued")), Some(verified)].into_iter();
    let mut lost = [Some(pending("running")), None].into_iter();
    let (winner, cancelled) = tokio::join!(
        poll_identity(true, || ready(Ok(available.next().unwrap()))),
        poll_identity(true, || ready(Ok(lost.next().unwrap()))),
    );
    assert!(winner.unwrap().is_some());
    assert!(cancelled.unwrap().is_none());
    assert_eq!((available.len(), lost.len()), (0, 0));
}
