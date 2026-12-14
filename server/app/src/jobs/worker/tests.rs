use super::RetryPolicy;

#[test]
fn retry_budget_is_bounded() {
    let policy = RetryPolicy {
        limit: 3,
        base: 1000,
    };
    assert_eq!(
        (0..4).map(|n| policy.delay(n)).collect::<Vec<_>>(),
        [Some(1000), Some(2000), Some(3600), None]
    );
    assert_eq!(RetryPolicy { limit: 0, base: 10 }.delay(0), None);
}
