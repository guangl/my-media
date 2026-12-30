use super::{newer_stable, report, version};

#[test]
fn release_report_includes_running_build_without_waiting_for_updates() {
    let current = report();
    assert_eq!(current["running"], env!("CARGO_PKG_VERSION"));
    assert_eq!(current["api"], 1);
    assert_eq!(current["built"], env!("MYMEDIA_BUILD_EPOCH"));
    assert_eq!(
        current["revision"].as_str(),
        option_env!("MYMEDIA_SOURCE_REVISION")
    );
}

#[test]
fn candidates_upgrade_to_the_matching_stable_release() {
    assert_eq!(newer_stable("v1.0.0", "1.0.0-rc.1"), Some(true));
    assert_eq!(newer_stable("v1.0.0", "1.0.0"), Some(false));
    assert_eq!(newer_stable("v0.1.0", "1.0.0-rc.1"), Some(false));
    assert_eq!(newer_stable("v1.0.0-rc.1", "0.1.0"), None);
}

#[test]
fn stable_release_tags() {
    assert!(version("v1.12.3") > version("1.9.11"));
    assert_eq!(version("0.1.0"), Some([0, 1, 0]));
    for bad in [
        "dev",
        "1.2",
        "v1.2.3-beta",
        "1.2.3.4",
        "1.2.01",
        "+1.2.3",
        "1..3",
    ] {
        assert_eq!(version(bad), None);
    }
}
