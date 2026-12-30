use super::captions::{chinese, embedded, index, partial};
use super::files::File;
use super::probe::{
    TRANSIENT, cached_tracks, complete_tracks, embedded_tracks, missing_video_details,
    persist_probe, probe, probe_file,
};
use super::sidecars::{available, discover};
use super::{file_version, same};
use serde_json::json;
use std::{env, fs, os::unix::fs::symlink};
use subtitle_core::language;
use tempfile::tempdir;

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

#[tokio::test]
async fn embedded_tracks_reuse_only_the_current_file_and_complete_subtitle_flags() {
    let dir = tempdir().unwrap();
    let file = dir.path().canonicalize().unwrap().join("sample.mp4");
    fs::write(&file, b"test file").unwrap();
    let version = file_version(&file, &file.metadata().unwrap());
    let path = file.to_str().unwrap();
    let fingerprint = format!("{version}:0");
    let mut probe = json!({"format":{"duration":"2.0"},"streams":[
        {"codec_type":"video","codec_name":"h264"},
        {"codec_type":"subtitle","codec_name":"mov_text","disposition":{"forced":0,"comment":0,"hearing_impaired":1}}]});
    assert!(complete_tracks(&probe));
    persist_probe(path, &version, probe.to_string().as_bytes()).await;
    assert!(cached_tracks(path, &version).await.is_none());
    assert_eq!(
        embedded_tracks(path, &fingerprint).await,
        Some(probe.clone())
    );
    fs::write(&file, b"replacement video").unwrap();
    assert!(!same(path, &fingerprint));
    assert!(embedded_tracks(path, &fingerprint).await.is_none());
    assert!(missing_video_details(path, &fingerprint).await.is_none());
    fs::remove_file(probe_file(path, &version)).unwrap();
    persist_probe(path, &version, &vec![0; 256 * 1024 + 1]).await;
    assert!(!probe_file(path, &version).exists());
    for flag in ["forced", "comment", "hearing_impaired"] {
        let value = probe["streams"][1]["disposition"][flag].take();
        assert!(!complete_tracks(&probe));
        probe["streams"][1]["disposition"][flag] = value;
    }
    probe["streams"].as_array_mut().unwrap().pop();
    assert!(complete_tracks(&probe));
    assert!(!complete_tracks(&json!({"streams":[]})));
}

#[tokio::test]
#[ignore = "requires the loopback inspector and AVC sample in tests/host_regressions.py"]
async fn retries_invalid_inspector_reports_without_caching_or_following_subtitle_links() {
    let path = env::var("MYMEDIA_TEST_AVC").unwrap();
    let meta = fs::metadata(&path).unwrap();
    let version = file_version(path.as_ref(), &meta);
    let file = File {
        path: path.clone(),
        version: version.clone(),
        bytes: meta.len(),
    };
    let subtitle = std::path::Path::new(&path).with_extension("srt");
    fs::write(&subtitle, "not a subtitle").unwrap();
    assert_eq!(probe(&file, false).await.0, TRANSIENT);
    assert!(!probe_file(&path, &version).exists());
    fs::remove_file(&subtitle).unwrap();
    symlink(&path, &subtitle).unwrap();
    let info = missing_video_details(&path, &format!("{version}:0"))
        .await
        .unwrap();
    assert_eq!(info["fileBytes"], meta.len());
    assert_eq!(info["video"], "h264");
}
