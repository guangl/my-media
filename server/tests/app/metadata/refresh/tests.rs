use super::translation::library_enabled;
#[test]
fn explicit_library_selection_can_restrict_or_disable_automation() {
    assert!(library_enabled("*", "a"));
    assert!(library_enabled("b, a", "a"));
    assert!(!library_enabled("b,c", "a"));
    assert!(!library_enabled("", "a"));
    assert!(!library_enabled("0", "a"));
}
