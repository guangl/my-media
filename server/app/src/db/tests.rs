use super::limits::capacity;

#[test]
fn automatic_limits_reserve_cpu_for_playback() {
    assert_eq!(capacity("deep", 2), 1);
    assert_eq!(capacity("subtitle", 8), 2);
    assert_eq!(capacity("metadata", 16), 4);
    assert_eq!(capacity("scan", 4), 2);
    assert_eq!(capacity("file", 8), 1);
}
