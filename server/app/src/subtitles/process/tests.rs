use super::local::label;
use crate::media::{captions, subtitle_text};
use crate::subtitles::providers::target_language;
use subtitle_core::Cue;

#[test]
fn keeps_the_bridge_compatible_while_preserving_regional_targets() {
    for (locale, target) in [
        ("zh-CN", "zh"),
        ("zh-HK", "zh-HK"),
        ("zh-Hant", "zh-TW"),
        ("en-GB", "en-GB"),
        ("ja-JP", "ja-JP"),
        ("../en", ""),
    ] {
        assert_eq!(target_language(locale), target);
    }
}

#[test]
fn rejects_obviously_mislabeled_text_and_markup_only() {
    let matches = |text: &str, locale: &str| {
        subtitle_text::matches(
            &[Cue {
                start: 0,
                end: 1000,
                text: text.into(),
            }],
            locale,
            true,
        )
    };
    assert!(!matches("<i>中文</i>", "en-US"));
    assert!(!matches("<i>Hello</i>", "zh-CN"));
    assert!(!matches("東京はとてもいいところです", "zh-HK"));
    assert!(matches("東京はとてもいいところです", "ja-JP"));
    assert!(matches("Hello", "en-US"));
    assert!(matches("你好", "zh-CN"));
}

#[test]
fn archive_labels_retain_track_qualifiers_after_a_rename() {
    assert_eq!(label("It.en.srt", "It", false), "en.srt");
    assert_eq!(label("It.srt", "New title", false), "");
    assert_eq!(
        label("A.film.[eng].sdh.srt", "New title", false),
        ".[eng].sdh"
    );
    assert_eq!(label("en.srt", "", true), "en.srt");
    for name in [
        "Old.forced.en.srt",
        "Old.ja.signs.srt",
        "Old.commentary.[de].ass",
    ] {
        assert!(captions::partial(label(name, "New title", false)), "{name}");
    }
}
