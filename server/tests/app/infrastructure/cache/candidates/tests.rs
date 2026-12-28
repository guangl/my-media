use super::headroom;

#[test]
fn refuses_unknown_or_shared_memory_pressure() {
    let info = "maxmemory_policy:noeviction\r\nused_memory:2000000\r\nmaxmemory:8388608\r\n";
    assert!(headroom(info, None));
    assert!(headroom(&info.replace("8388608", "0"), Some(8388608)));
    assert!(!headroom(info, Some(2000000)));
    for invalid in [
        info.replace("noeviction", "allkeys-lru"),
        info.replace("8388608", "0"),
        info.replace("2000000", "7000000"),
        String::new(),
    ] {
        assert!(!headroom(&invalid, None));
    }
}
