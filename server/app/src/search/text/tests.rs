use super::{Rank, Text, allows_typo, fold, grams};

#[test]
fn limits_approximate_matching_to_names() {
    for q in [
        "ab cd",
        "wtdh",
        "星空",
        "tt12345",
        "show.mkv",
        "x/y/z",
        &"a".repeat(33),
    ] {
        assert!(!allows_typo(q), "{q}");
    }
    for q in ["planet", "星际旅行", "サクラ", "blue planet"] {
        assert!(allows_typo(q), "{q}");
    }
    let text = Text::new("星际旅行", "Star Trek", "abcdef", "planet");
    let names: Vec<_> = text.spellings().collect();
    assert!(names.contains(&"star trek") && names.contains(&"星际旅行"));
    assert!(!names.contains(&"abcdef") && !names.contains(&"planet"));
}

#[test]
fn preserves_latin_text_and_indexes_kana_readings() {
    let title = Text::new("TV カード", "さくら", "", "聲優");
    for q in ["tv カード", "tv かーど", "kaado", "sakura", "声优"] {
        assert!(title.rank(q).is_some(), "{q}");
        assert!(title.tokens().is_superset(&grams(q)));
    }
    assert_eq!(fold("abc-123 サクラ"), "abc-123 さくら");
    assert_eq!(fold("傳說"), "传说");
    assert_eq!(title.rank("kado"), None);
}

#[test]
fn chinese_titles_and_initials_outrank_mentions() {
    let title = Text::new("我推的孩子", "Oshi no Ko", "TT123", "花泽香菜");
    for q in [
        "孩子",
        "wtdhz",
        "wotui",
        "wotuidehaizi",
        "oshi",
        "tt123",
        "香菜",
    ] {
        assert!(title.rank(q).is_some(), "{q}");
        assert!(title.tokens().is_superset(&grams(q)));
    }
    assert_eq!(title.rank("我推的孩子"), Some(Rank::Exact));
    assert!(title.rank("孩子") < title.rank("香菜"));
    assert_eq!(title.rank("推子"), None);
}
