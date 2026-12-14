use super::System;

#[tokio::test]
async fn setup_does_not_require_database() {
    assert_eq!(System::new(None).database_status().await, "unconfigured");
}

#[tokio::test]
async fn connection_failure_is_bounded() {
    assert_eq!(
        System::new(Some("invalid-url".into()))
            .database_status()
            .await,
        "unavailable"
    );
}
