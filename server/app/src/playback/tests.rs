use super::range;
#[test]
fn handles_single_media_ranges() {
    for (input, expected) in [
        ("bytes=0-0", Some((0, 0))),
        ("bytes=3-99", Some((3, 7))),
        ("bytes=-2", Some((6, 7))),
        ("bytes=7-", Some((7, 7))),
        ("bytes=8-", None),
        ("bytes=1-0", None),
        ("bytes=-0", None),
        ("bytes=0-2,5-7", None),
    ] {
        assert_eq!(range(input, 8), expected);
    }
}
