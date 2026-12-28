use super::kind;

#[test]
fn explicit_media_type_overrides_documentary_inference() {
    assert_eq!(kind("documentary", "", ""), "movie");
    assert_eq!(kind("documentary", "1", ""), "tv");
    assert_eq!(kind("documentary", "1", "movie"), "movie");
}
