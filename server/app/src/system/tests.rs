use super::System;

async fn status(url: Option<String>) -> &'static str {
    let system = System::new(url);
    system.database.probe(&system.budget).await.0
}

#[tokio::test]
async fn setup_does_not_require_database() {
    assert_eq!(status(None).await, "unconfigured");
}

#[tokio::test]
async fn connection_failure_is_bounded() {
    assert_eq!(status(Some("invalid-url".into())).await, "unavailable");
}

#[tokio::test]
async fn workers_share_configuration_but_not_request_capacity() {
    let system = System::new(None);
    let worker = system.database.clone();
    assert!(worker.ready().await.is_err());
    assert!(worker.conn().await.is_err());
    let permits: Vec<_> = std::iter::from_fn(|| system.budget.try_acquire(false)).collect();
    let error = system
        .database
        .setup(&system.budget, Default::default())
        .await
        .unwrap_err();
    assert_eq!(error.code, connectrpc::ErrorCode::ResourceExhausted);
    drop(permits);
    assert!(worker.configured().is_none());
    assert_eq!(worker.probe(&system.budget).await.0, "unconfigured");
}
