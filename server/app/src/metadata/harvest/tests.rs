use super::{apply, front_width, jacket_url, private_summary};
use serde_json::json;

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

#[test]
fn prefers_chinese_then_original_over_english_promotions() {
    let data = json!({"description":"Site promotion","description_original":"作品の紹介"});
    assert_eq!(
        private_summary("zh-CN", Some("简介"), &data, &json!({})).as_deref(),
        Some("简介")
    );
    assert_eq!(
        private_summary("zh-CN", None, &data, &json!({})).as_deref(),
        Some("作品の紹介")
    );
    assert_eq!(
        private_summary(
            "zh-CN",
            None,
            &json!({"description":"Site promotion"}),
            &json!({})
        ),
        None
    );
    assert_eq!(
        apply::patch(&json!({"fields":{"series":"First Impression"}}), "", "")["movieSeries"],
        "First Impression"
    );
}
