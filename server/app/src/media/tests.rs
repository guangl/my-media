use super::captions::{chinese, embedded, index, localized, partial};
use super::files::File;
use super::sidecars::{available, discover};
use super::{file_version, language, same, subtitle_text};
use serde_json::json;
use std::fs;
use subtitle_core::Cue;
use tempfile::tempdir;

fn dialogue(lines: &[&str]) -> Vec<Cue> {
    lines
        .iter()
        .enumerate()
        .map(|(i, text)| Cue {
            start: (i as i64) * 2000,
            end: (i as i64) * 2000 + 1000,
            text: (*text).to_owned(),
        })
        .collect()
}

#[test]
fn language_checks_do_not_mistake_chinese_credits_for_translated_dialogue() {
    const ENGLISH: &str = "Our train will arrive at the station just before sunset.";
    let mut track = dialogue(&[ENGLISH; 36]);
    for cue in &mut track[..3] {
        cue.text = "本片字幕由制作小组翻译并校对".into();
    }
    for labelled in [true, false] {
        assert!(!subtitle_text::dialogue(&track, "zh-TW", labelled));
    }
    assert_eq!(subtitle_text::detected(&track), Some("en"));
    assert!(subtitle_text::dialogue(&track, "en", true));

    // Fill more than the former 16 KiB prefix. The ending still counts.
    let intro = "这是很长的片头字幕".repeat(100);
    for cue in &mut track[..24] {
        cue.text = intro.clone();
    }
    assert_ne!(subtitle_text::detected(&track), Some("zh"));
    assert!(!subtitle_text::dialogue(&track, "zh-CN", true));
}

#[test]
fn bilingual_tracks_need_script_throughout_even_when_the_first_and_last_parts_match() {
    let mut track = dialogue(&["See you soon."; 18]);
    for cue in track.iter_mut().step_by(3) {
        cue.text = "<i>我们明天见。</i> See you tomorrow.".into();
    }
    assert!(subtitle_text::dialogue(&track, "zh", true));
    assert!(subtitle_text::dialogue(&track, "zh-Hant", false));
    assert!(subtitle_text::dialogue(&track, "en-GB", true));
    assert_eq!(subtitle_text::detected(&track), Some("zh"));
    track[6].text = "See you tomorrow.".into();
    assert!(!subtitle_text::dialogue(&track, "zh", true));
    assert_ne!(subtitle_text::detected(&track), Some("zh"));
}

#[test]
fn short_labels_and_unlabelled_japanese_do_not_turn_kanji_titles_into_chinese_tracks() {
    assert!(subtitle_text::dialogue(&dialogue(&["你好！"]), "zh", true));
    assert!(subtitle_text::dialogue(&dialogue(&["Hello!"]), "en", true));
    assert!(!subtitle_text::dialogue(&[], "zh", true));
    let title = dialogue(&["東京駅周辺観光案内"]);
    assert!(!subtitle_text::dialogue(&title, "zh", false));
    assert!(!subtitle_text::dialogue(&title, "ja", true));
    assert_eq!(subtitle_text::detected(&title), None);
    let japanese = dialogue(&["明日は学校まで一緒に歩いて行きませんか。"; 8]);
    assert_eq!(subtitle_text::detected(&japanese), Some("ja"));
    assert!(subtitle_text::dialogue(&japanese, "ja", false));
    assert!(!subtitle_text::dialogue(&japanese, "zh", false));
    assert!(!subtitle_text::dialogue(&japanese, "zh", true));
}

#[test]
fn markup_or_effects_cannot_identify_a_track_but_real_dialogue_after_them_can() {
    let empty = dialogue(&[
        "[掌声]",
        "（音乐响起）",
        "【无人说话】",
        "<i>123</i>",
        "♪ … ♪",
    ]);
    assert_eq!(subtitle_text::detected(&empty), None);
    assert!(!subtitle_text::dialogue(&empty, "zh", true));
    let effects = dialogue(&[r#"{\fn字体}<font face="中文">[响声] It is time to go.</font>"#; 12]);
    assert!(!subtitle_text::dialogue(&effects, "zh", true));
    assert!(subtitle_text::dialogue(&effects, "en", true));
    let spoken = dialogue(&["（叹气）我们还是现在就去车站吧。"; 6]);
    assert!(subtitle_text::dialogue(&spoken, "zh", false));
}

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

#[test]
fn chinese_partial_labels_exclude_only_the_marked_track() {
    let video = File {
        path: "Film.mp4".into(),
        version: String::new(),
        bytes: 1,
    };
    for label in [
        "简体中文强制字幕",
        "强制对白",
        "简体中文强制对白",
        "繁體中文強制對白字幕軌",
        "繁體中文強制字幕軌",
        "简中仅强制",
        "中文（仅招牌）",
        "僅字幕牌",
        "只含标牌",
        "中文僅畫面文字",
        "仅外语字幕",
        "導演解說",
        "简体中文导演评论字幕",
        "仅特效字幕",
    ] {
        let track = json!({"kind":"subtitle","language":"zho","title":label});
        assert!(!embedded(&json!([track]), "zh-TW"), "{label}");
        let mut imports = Vec::new();
        let files = index(
            std::slice::from_ref(&video),
            vec![format!("Film.zh.{label}.srt").into()],
            &mut imports,
            "zh-CN",
            true,
        );
        let inventory = &files[&video.path];
        assert_eq!(inventory.sidecar, Some("yes"));
        assert!(!inventory.target && inventory.pending.is_empty(), "{label}");
        assert!(imports.is_empty(), "{label}");
    }
    for label in [
        "中英双语",
        "简体中文完整版",
        "繁體中文非強制字幕",
        "简体中文含强制字幕",
        "繁體中文非強制對白",
        "简体中文含强制对白",
        "中英双语特效字幕",
        "中英雙語字幕",
        "中英雙語完整版",
        "中文字幕（聽障）",
    ] {
        assert!(!partial(label), "{label}");
        let tracks = json!([
            {"kind":"subtitle","language":"zho","title":"仅招牌"},
            {"kind":"subtitle","language":"und","title":label}
        ]);
        assert!(embedded(&tracks, "zh-CN"), "{label}");
    }
    for label in ["中英双语特效字幕组", "无中英双语字幕", "中英雙語完整版預告"]
    {
        assert_eq!(chinese(&format!("{label}.srt")), "unknown", "{label}");
        assert!(!language::matches(label, "zh-TW"), "{label}");
    }
}
