use super::captions::{chinese, embedded, index, localized};
use super::files::File;
use super::sidecars::{available, discover};
use super::{file_version, language, same};
use serde_json::json;
use std::fs;
use tempfile::tempdir;

#[test]
fn classifies_full_italian_tracks_and_preserves_bilingual_priority() {
    assert_eq!(chinese("full.ITA.srt"), "no");
    assert_eq!(chinese("it.srt"), "no");
    assert_eq!(chinese("Movie (2012).full.ita.srt"), "no");
    assert_eq!(chinese("full.ita.chs.srt"), "yes");
    assert_eq!(chinese("full.editor.srt"), "unknown");
    assert_eq!(chinese("It (2017).srt"), "unknown");
}

#[test]
fn import_keeps_ambiguous_italian_labels_in_place() {
    let movie = File {
        path: "Film.mp4".into(),
        version: String::new(),
        bytes: 1,
    };
    let mut imports = vec![];
    let subtitles = [
        "full.ita",
        "extra.ita",
        "full.ita.bak",
        "it",
        "forced.eng",
        "eng.signs",
        "commentary.chs",
    ]
    .into_iter()
    .map(|label| format!("Subs/Film.{label}.srt").into())
    .collect();
    index(&[movie], subtitles, &mut imports, "it-IT", false);
    assert_eq!(
        imports
            .iter()
            .map(|(_, _, tag)| tag.as_str())
            .collect::<Vec<_>>(),
        ["full.ita.srt", "it.srt"]
    );
}

#[test]
fn romanian_subtitles_need_a_complete_language_label_to_be_archived() {
    for code in ["ro", "RON", "rum"] {
        assert_eq!(language::tag(code), "ro");
        assert!(language::matches(&format!("full.{code}.srt"), "ro-RO"));
        assert!(!language::matches(&format!("{code}.srt"), "ru-RU"));
        assert_eq!(chinese(&format!("{code}.srt")), "no");
        assert_eq!(chinese(&format!("full.{code}.srt")), "no");
    }
    assert_eq!(chinese("ro-RO.srt"), "no");
    assert_eq!(chinese("rum.chs.srt"), "yes");
    for suffix in [
        "notes.rum.srt",
        "rum.bak.srt",
        "full.rom.srt",
        "Rum (2010).srt",
    ] {
        assert_eq!(chinese(suffix), "unknown", "{suffix}");
    }
}

#[tokio::test]
async fn subtitle_discovery_separates_bitmap_tracks_and_longer_video_names() {
    let dir = tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    for name in [
        "a.mkv",
        "a.extended.mkv",
        "a.extended.en.srt",
        "a.zh.srt",
        "a.en.idx",
        "a.en.sub",
        "a.fr.idx",
        "a.sup",
    ] {
        fs::write(path(name), b"data").unwrap();
    }
    let video = path("a.mkv");
    let video = video.to_str().unwrap();
    assert_eq!(discover(video, "").await, vec![path("a.zh.srt")]);
    assert_eq!(
        available(video, "", true).await,
        vec![path("a.en.idx"), path("a.sup"), path("a.zh.srt")]
    );
}

#[test]
fn changing_a_cue_invalidates_the_shared_audio_fingerprint() {
    let dir = tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("record.flac");
    fs::write(&path, b"audio").unwrap();
    let fingerprint = || format!("{}:music", file_version(&path, &path.metadata().unwrap()));
    let original = fingerprint();
    assert!(same(path.to_str().unwrap(), &original));
    fs::write(path.with_extension("cue"), b"new track boundaries").unwrap();
    assert!(!same(path.to_str().unwrap(), &original));
    assert!(same(path.to_str().unwrap(), &fingerprint()));
}

#[test]
fn recognizes_library_languages_in_tracks_and_managed_filenames() {
    for (locale, tag, label) in [
        ("zh-CN", "zh", "chs"),
        ("zh-TW", "zh-Hant", "繁體中文"),
        ("zh-HK", "zh-Hant", "ZHO"),
        ("en-US", "en", "eng"),
        ("en-GB", "en", "English"),
        ("ja-JP", "ja", "JPN"),
        ("ko-KR", "ko", "kor"),
        ("fr-FR", "fr", "fre"),
        ("de-DE", "de", "ger"),
        ("es-ES", "es", "spa"),
        ("it-IT", "it", "ita"),
        ("pt-BR", "pt", "por"),
        ("ru-RU", "ru", "rus"),
        ("th-TH", "th", "tha"),
        ("hi-IN", "hi", "hin"),
    ] {
        assert_eq!(language::tag(locale), tag);
        for value in [
            label.to_owned(),
            format!("mymedia.{tag}.srt"),
            format!("import-0123456789abcdef.{tag}.ass"),
            format!("track-0.{tag}.srt"),
            format!("full.{label}.vtt"),
        ] {
            assert!(language::matches(&value, locale), "{value} / {locale}");
        }
        assert!(!language::matches("unrelated.srt", locale));
    }
    assert!(language::matches("简英双语", "en-US"));
    assert!(language::matches("繁日", "ja-JP"));
    assert!(language::matches("Movie.[eng].繁體中文.srt", "zh_CN"));
    assert!(!language::matches("English.en-GB.srt", "zh-CN"));
    assert_eq!(chinese("en-GB.srt"), "no");
    assert!(!language::matches("en.hi.srt", "hi-IN"));
    assert!(!language::matches("It.unknown.srt", "it-IT"));
    assert!(!language::matches("It (2017).srt", "it-IT"));
    for unknown in ["", "und", "en/../test", "zh-../../", "not-a-locale", "xx"] {
        assert_eq!(language::tag(unknown), "");
        assert!(!language::matches("unknown.srt", unknown));
    }
}

#[test]
fn keeps_target_language_separate_from_chinese_inventory() {
    let file = File {
        path: "Film.mkv".into(),
        version: String::new(),
        bytes: 1,
    };
    let inventory = |names: &[&str], language: &str| {
        index(
            std::slice::from_ref(&file),
            names
                .iter()
                .map(|s| format!("Film.{s}.srt").into())
                .collect(),
            &mut vec![],
            language,
            false,
        )
        .remove(&file.path)
        .unwrap()
    };
    let en = inventory(&["full.eng", "chs"], "en-GB");
    assert_eq!(en.sidecar, Some("yes"));
    assert!(en.target);
    let ja = inventory(&["full.eng", "chs"], "ja-JP");
    assert_eq!(ja.sidecar, Some("yes"));
    assert!(!ja.target);
    let it = inventory(&["full.ita", "full.eng"], "it-IT");
    assert_eq!(it.sidecar, Some("no"));
    assert!(it.target);
    assert!(!inventory(&["forced.eng", "commentary.eng"], "en-US").target);
    let tracks = json!([
        {"kind":"audio","language":"en"},
        {"kind":"subtitle","language":"eng","title":"Commentary"},
        {"kind":"subtitle","language":"und","title":"日本語"},
        {"kind":"subtitle","language":"fre"}
    ]);
    assert!(!embedded(&tracks, "en-US"));
    assert!(embedded(&tracks, "fr-FR"));
    assert!(embedded(&tracks, "ja-JP"));
}

#[test]
fn script_conversion_preserves_subtitle_formatting_and_other_languages() {
    let original = "Style: 学校\r\nDialogue: 0,0:00:00.00,0:00:01.00,学校,,0,0,0,,{\\fn学校}欢迎<i>电车</i>\r\n";
    for target in ["zh-TW", "zh-HK"] {
        let expected = original.replace("欢迎<i>电车", "歡迎<i>電車");
        assert_eq!(localized(original, true, target), expected);
        assert_eq!(localized(&expected, true, target), expected);
    }
    assert_eq!(localized(original, true, "en-US"), original);
    assert_eq!(localized("歡迎來到學校", false, "zh-CN"), "欢迎来到学校");
}

#[test]
fn excludes_partial_tracks_without_discarding_sdh_or_changing_chinese_counts() {
    let raw = [
        json!({"codec_type":"subtitle","tags":{"language":"zho"},"disposition":{"forced":1}}),
        json!({"codec_type":"subtitle","tags":{"language":"eng"},"disposition":{"comment":1}}),
        json!({"codec_type":"subtitle","tags":{"language":"jpn","title":"Signs & songs"}}),
        json!({"codec_type":"subtitle","tags":{"language":"kor"},"disposition":{"hearing_impaired":1}}),
        json!({"codec_type":"subtitle","tags":{"language":"fre","title":"SDH"}}),
    ];
    let probed = media_probe_core::tracks::describe(&raw, 60.);
    assert_eq!(probed["chinese"], "yes");
    for locale in ["zh-CN", "zh-TW", "en-GB", "ja-JP"] {
        assert!(!embedded(&probed["tracks"], locale));
    }
    assert!(embedded(&probed["tracks"], "ko-KR"));
    assert!(embedded(&probed["tracks"], "fr-FR"));
    let title = json!([{"kind":"subtitle","language":"und","title":"中文字幕"}]);
    assert!(embedded(&title, "zh-CN"));
}
