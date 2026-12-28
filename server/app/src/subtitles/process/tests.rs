use super::local::label;
use crate::media::{captions, subtitle_text};
use crate::subtitles::{
    opensubtitles::{Downloads, candidates, trusted},
    providers::{UNAVAILABLE, named_sources, sources, target_language},
};
use reqwest::Url;
use serde_json::json;
use std::{fs, path::Path, time::Duration};
use subtitle_core::Cue;
use tempfile::tempdir;
use tokio::{io::AsyncReadExt, net::TcpListener, time::timeout};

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

#[test]
fn keeps_independent_verified_subtitle_candidates_in_language_order() {
    let item = |id, label| {
        json!({"attributes":{
            "language": label, "moviehash_match":true, "files":[{"file_id":id}]
        }})
    };
    let mut reply = json!({"data":[
        item(1,"ja"), item(2,"en"), item(2,"en"), item(3,"en-GB"),
        item(4,"en"), item(5,"en"), item(6,"en"), item(7,"en"), item(8,"en"),
        item(0,"en"), item(9,"../en"), item(10,"en")
    ]});
    for (index, flag) in [
        (4, "machine_translated"),
        (5, "foreign_parts_only"),
        (6, "ai_translated"),
    ] {
        reply["data"][index]["attributes"][flag] = json!(true);
    }
    reply["data"][7]["attributes"]["moviehash_match"] = json!(false);
    reply["data"][8]["attributes"]["files"] = json!([{"file_id":8},{"file_id":1}]);
    let ids = |allow| {
        candidates(&reply, "en-GB", allow)
            .into_iter()
            .map(|c| c.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(true), [3, 2, 10]);
    assert_eq!(ids(false), [3, 2, 10]);
    reply["data"][11]["attributes"]["language"] = json!("fr");
    let choices = candidates(&reply, "en-GB", true);
    assert_eq!(choices.iter().map(|c| c.id).collect::<Vec<_>>(), [3, 2, 1]);
    assert!(!choices[2].matched);
    assert_eq!(candidates(&reply, "en-GB", false).len(), 2);
    for url in [
        "https://opensubtitles.org.evil.test/path",
        "https://u:p@dl.opensubtitles.org/path",
        "https://dl.opensubtitles.org:8080/path",
    ] {
        assert!(!trusted(&Url::parse(url).unwrap()));
    }
    assert!(!named_sources(false).iter().any(|source| source.remote()));
}

#[tokio::test]
async fn advances_to_another_hash_match_but_stops_on_a_refused_ticket() {
    let item = |id| {
        json!({"attributes":{
            "language":"en", "moviehash_match":true, "files":[{"file_id":id}]
        }})
    };
    let reply = json!({"data":[item(1),item(1),item(2),item(3),item(4)]});
    let mut downloads = Downloads::new(&reply, "en-GB", true);
    let bad = downloads
        .next(async |id| {
            assert_eq!(id, 1);
            Ok(b"invalid".to_vec())
        })
        .await;
    assert!(matches!(bad, Some(Err(_))));
    let (choice, cues) = downloads
        .next(async |id| {
            assert_eq!(id, 2);
            Ok(b"1\n00:00:00,000 --> 00:00:01,000\nHello\n".to_vec())
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(choice.id, 2);
    assert_eq!(cues[0].text, "Hello");
    let third = downloads
        .next(async |id| {
            assert_eq!(id, 3);
            Ok(b"invalid".to_vec())
        })
        .await;
    assert!(matches!(third, Some(Err(_))));
    assert!(
        downloads
            .next(async |_| panic!("download limit exceeded"))
            .await
            .is_none()
    );

    let mut limited = Downloads::new(&reply, "en-GB", true);
    assert!(matches!(
        limited.next(async |_| Err(UNAVAILABLE)).await,
        Some(Err(UNAVAILABLE))
    ));
    assert!(
        limited
            .next(async |_| panic!("retried a refused ticket"))
            .await
            .is_none()
    );
}

#[tokio::test]
async fn a_stalled_mirror_leaves_other_inbox_candidates_available() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/captions", listener.local_addr().unwrap());
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let video = Path::new("/should/not/be/sent/Example.mkv");
    fs::write(
        root.join("Example.mkv.ja.srt"),
        "1\n00:00:01,000 --> 00:00:02,000\nこんにちは\n",
    )
    .unwrap();
    let mut entries = sources(
        Some(root),
        Some(&base),
        Some(&format!(
            "{base}/ ftp://invalid.test https://user:pw@wrong.test {base}/alt"
        )),
        Duration::from_millis(800),
    );
    assert_eq!(entries.len(), 3);
    let stall = async {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut data = [0; 1024];
        let n = socket.read(&mut data).await.unwrap();
        let request = std::str::from_utf8(&data[..n]).unwrap();
        assert!(request.starts_with("GET /captions/Example.mkv.en.srt HTTP/1.1"));
        assert!(!request.contains("should/not/be/sent"));
        // Hold the socket open without sending any bytes.
        socket
    };
    let (result, socket) = tokio::join!(
        entries[1].read(video, "en"),
        timeout(Duration::from_secs(3), stall)
    );
    drop(socket.unwrap());
    assert!(matches!(result, Err(UNAVAILABLE)));
    assert!(!entries[1].available());
    assert!(entries[2].available());
    assert!(entries[0].read(video, "../en").await.is_err());
    let cues = entries[0].read(video, "ja").await.unwrap().unwrap();
    assert_eq!(cues[0].text, "こんにちは");
}
