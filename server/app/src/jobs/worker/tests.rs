use super::{RetryPolicy, scan_failure};
use crate::db::invalid;
use connectrpc::ConnectError;
use std::time::Duration;

#[test]
fn retry_budget_is_bounded() {
    let policy = RetryPolicy {
        limit: 3,
        base: 1000,
        timeout: Duration::from_secs(3600),
    };
    assert_eq!(
        (0..4).map(|n| policy.delay(n)).collect::<Vec<_>>(),
        [Some(1000), Some(2000), Some(3600), None]
    );
    assert_eq!(RetryPolicy { limit: 0, ..policy }.delay(0), None);
}

#[test]
fn preserves_scan_diagnostics_without_exposing_infrastructure_errors() {
    let detached = "媒体目录所在设备已变化，暂缓确认缺失";
    assert_eq!(scan_failure(&invalid(detached)), detached);
    assert_eq!(
        scan_failure(&ConnectError::unavailable("private connection details")),
        "媒体目录不可用或读取失败"
    );
}
