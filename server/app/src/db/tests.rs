use super::{display_server_name, limits::capacity};

#[test]
fn rebrands_only_the_legacy_default_server_name() {
    assert_eq!(display_server_name("MyMedia"), "片屿");
    assert_eq!(display_server_name("家庭媒体库"), "家庭媒体库");
    assert_eq!(display_server_name("MyMedia NAS"), "MyMedia NAS");
}

#[test]
fn automatic_limits_reserve_cpu_for_playback() {
    assert_eq!(capacity("deep", 2), 1);
    assert_eq!(capacity("subtitle", 8), 2);
    assert_eq!(capacity("metadata", 16), 4);
    assert_eq!(capacity("scan", 4), 2);
    assert_eq!(capacity("file", 8), 1);
}
