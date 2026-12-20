use super::{front_width, jacket_url};

#[test]
fn distinguishes_previews_from_full_jackets() {
    assert_eq!(front_width(147, 200), 147);
    assert_eq!(front_width(800, 538), 400);
    assert_eq!(front_width(480, 720), 480);
    assert_eq!(
        jacket_url("ABC-123").as_deref(),
        Some("https://pics.dmm.co.jp/digital/video/abc00123/abc00123pl.jpg")
    );
    assert!(jacket_url("ABC-123/extra").is_none());
}
