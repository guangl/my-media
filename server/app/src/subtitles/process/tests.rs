use super::{
    discover::{self, Provider, Scope},
    local::{self, label},
    publish::{indexed, output_path},
    resolve::Translation,
    review::{Dialogue, sample_time},
    timing::Inspector,
    whisper_percent,
};
use crate::media::{captions, subtitle_text, version};
use crate::subtitles::{
    Task,
    opensubtitles::{Downloads, candidates, trusted},
    providers::{REJECTED, UNAVAILABLE, named_sources, sources, target_language},
};
use reqwest::Url;
use serde_json::json;
use std::{env, fs, path::Path, process::Command, thread, time::Duration};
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

#[test]
fn only_subscribed_intake_enables_automatic_sources_by_default() {
    for (configured, intake) in [(false, false), (false, true), (true, false), (true, true)] {
        assert_eq!(
            discover::enabled(None, configured, intake),
            configured && intake
        );
        assert!(discover::enabled(Some("1"), configured, intake));
        for value in ["0", "false", "typo"] {
            assert!(!discover::enabled(Some(value), configured, intake));
        }
    }
}

#[test]
fn interrupted_archive_write_cannot_claim_an_identical_legacy_sidecar() {
    let root = tempdir().unwrap();
    let video = root.path().join("movie.mkv");
    let legacy = video.with_extension("mymedia.zh.srt");
    let managed = root.path().join("managed");
    let expected = managed.join("mymedia.zh.srt");
    fs::create_dir(&managed).unwrap();
    fs::write(&legacy, b"unchanged").unwrap();
    let mut task: Task = serde_json::from_value(json!({
        "kind":"movie","file_id":"", "language":"zh-CN","auto_fill":true,"review":false,
        "root":root.path(),"path":video,"duration":1800.0, "lease":"", "version":"",
        "digest":blake3::hash(b"unchanged").to_hex().to_string(), "reserved_identity":"a".repeat(64)
    }))
    .unwrap();
    assert_eq!(output_path(&task, &managed, "zh").unwrap(), expected);
    task.reserved_identity = None;
    assert_eq!(output_path(&task, &managed, "zh").unwrap(), legacy);
    fs::write(&expected, b"managed").unwrap();
    assert_eq!(output_path(&task, &managed, "zh").unwrap(), expected);
    assert_eq!(fs::read(&legacy).unwrap(), b"unchanged");
}

#[test]
fn recovery_reuses_only_an_acknowledged_track_for_the_same_locale_and_source() {
    let mut task: Task = serde_json::from_value(json!({
        "file_id":"", "language":"zh-CN","auto_fill":true,"review":false,
        "root":"/media", "path":"/media/a.mkv", "duration":300.0,
        "lease":"", "version":"", "digest":"d", "covered":true,
        "generated":{"tag":"zh","digest":"d","timingSource":"s","rejectedSources":{"key":"hash"}}
    }))
    .unwrap();
    assert!(!indexed(&task, "zh", "d"));
    task.timing_source = Some("s".into());
    assert!(indexed(&task, "zh", "d"));
    assert!(!indexed(&task, "en", "d"));
    assert!(!indexed(&task, "zh", "new"));
    task.covered = false;
    assert!(!indexed(&task, "zh", "d"));
}

#[test]
fn public_search_never_opens_for_private_or_review_jobs() {
    let mut task: Task = serde_json::from_value(json!({
        "kind":"series","file_id":"", "language":"zh-CN","auto_fill":true,"review":false,
        "root":"/media","path":"/media/video.mkv","duration":1800.0,
        "lease":"", "version":"", "digest": null
    }))
    .unwrap();
    assert_eq!(
        discover::providers(&task, true, true),
        vec![
            Provider::OpenSubtitles,
            Provider::Shooter,
            Provider::Archive
        ]
    );
    assert_eq!(
        discover::providers(&task, false, true),
        vec![Provider::OpenSubtitles]
    );
    assert!(discover::providers(&task, false, false).is_empty());
    task.review = true;
    assert!(discover::providers(&task, true, true).is_empty());
    task.review = false;
    task.private = true;
    assert!(discover::providers(&task, true, true).is_empty());
    task.private = false;
    task.path = "/media/.Private-Video/other.mkv".into();
    assert!(!discover::providers(&task, true, true).is_empty());
    task.path = "/media/video.mkv".into();
    task.root = "/media/.private-video".into();
    assert!(!discover::providers(&task, true, true).is_empty());
}

#[test]
fn public_subtitles_need_dialogue_beyond_translator_credits() {
    let mut cues: Vec<_> = (0..36)
        .map(|i| Cue {
            start: i * 100_000,
            end: i * 100_000 + 1500,
            text: "There are several people waiting for a train.".into(),
        })
        .collect();
    cues[0].text = "字幕校对".into();
    assert!(!discover::dialogue(&cues, "zh"));
    assert!(discover::dialogue(&cues, "en"));
    for cue in &mut cues {
        cue.text = "火车还有五分钟就到了。".into();
    }
    assert!(discover::dialogue(&cues, "zh-Hant"));
    assert!(!discover::dialogue(&cues, "ja"));
    assert!(!discover::dialogue(&[], "zh"));
    assert!(discover::distributed(&cues, 3600.));
    assert!(!discover::distributed(&cues[..22], 3600.));
    assert!(!discover::distributed(&cues[..1], 3600.));
    cues.retain(|c| c.start < 1_200_000 || c.start >= 2_400_000);
    assert!(!discover::distributed(&cues, 3600.));
}

#[test]
fn long_reviews_sample_each_third_first_without_changing_the_frame_budget() {
    let lines = ["你今天怎么来了", "我們明天再見吧", "这到底是怎么回事"];
    for duration in [14., 179.9, 180., 3600.] {
        let mut times = (1..=captions::review_frames(duration))
            .map(|frame| sample_time(duration, frame))
            .collect::<Vec<_>>();
        if duration < 180. {
            assert_eq!(times.len(), 6);
            for (i, time) in times.iter().enumerate() {
                assert_eq!(*time, duration * (i + 1) as f64 / 7.);
            }
        } else {
            assert_eq!(times.len(), 36);
            for (i, time) in times.iter().take(3).enumerate() {
                assert_eq!((time * 3. / duration) as usize, i);
            }
        }
        let mut dialogue = Dialogue::default();
        for (i, line) in lines.iter().enumerate() {
            assert_eq!(dialogue.confirm(line, times[i], duration), i == 2);
        }
        times.sort_unstable_by(f64::total_cmp);
        assert!(times.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(times[0] > 0. && *times.last().unwrap() < duration);
    }
}

#[test]
fn a_localised_insert_or_repeated_overlay_cannot_confirm_a_long_film() {
    let mut dialogue = Dialogue::default();
    let overlay = "你今天怎么来了\n我們明天再見吧\n这到底是怎么回事";
    for time in [20., 150., 240.] {
        assert!(!dialogue.confirm(overlay, time, 300.));
    }
    assert!(!dialogue.confirm("大家一起吃飯吧", 30., 300.));
    assert!(!dialogue.confirm("一切都在我的计划中", 80., 300.));
    assert!(!dialogue.confirm("大家一起吃飯吧", 260., 300.));
    assert!(!dialogue.confirm("我也想知道啊", 200., 300.));
    assert!(dialogue.confirm("今天是誰的生日？", 100., 300.));
}

#[tokio::test]
async fn automatic_foreign_tracks_do_not_block_native_speech_without_translation() {
    // Isolate process-wide roots and endpoint configuration from parallel tests.
    const CHILD: &str = "MYMEDIA_TEST_SUBTITLE_RESOLVER_CHILD";
    let Some(root) = env::var_os(CHILD) else {
        let tmp = tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let media = root.join("media");
        let data = root.join("data");
        fs::create_dir(&media).unwrap();
        fs::create_dir(&data).unwrap();
        for configured in [false, true] {
            let mut cmd = Command::new(env::current_exe().unwrap());
            cmd.args(["--exact", thread::current().name().unwrap()])
                .env(CHILD, &media)
                .env("MYMEDIA_MEDIA_ROOT", &media)
                .env("MYMEDIA_DATA_DIR", &data)
                .env("MYMEDIA_TRANSLATION_URL", "http://127.0.0.1:1")
                .env_remove("MYMEDIA_TRANSLATION_TOKEN");
            if configured {
                cmd.env("MYMEDIA_TRANSLATION_TOKEN", "test");
            }
            let output = cmd.output().unwrap();
            let log = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && log.contains("1 passed"), "{log}");
        }
        return;
    };
    let configured = env::var_os("MYMEDIA_TRANSLATION_TOKEN").is_some();
    let video = Path::new(&root).join(if configured { "A.mkv" } else { "B.mkv" });
    fs::write(&video, b"fixture").unwrap();
    let mut task: Task = serde_json::from_value(json!({
        "file_id":"", "language":"zh-TW", "auto_fill":true, "review":false,
        "root":Path::new(&root), "path":video, "duration":60., "lease":"",
        "version":format!("{}:0", version(&video.metadata().unwrap()))
    }))
    .unwrap();
    let mut policy = Translation::new(&task);
    assert_eq!(policy.transcription(false, false), Err(UNAVAILABLE));
    assert_eq!(policy.transcription(false, true), Err(REJECTED));
    fs::write(
        video.with_extension("en.srt"),
        concat!(
            "1\n00:00:01,000 --> 00:00:02,000\n字幕校对\n\n",
            "2\n00:00:03,000 --> 00:00:04,000\nWhere are we?\n\n",
            "3\n00:00:05,000 --> 00:00:06,000\nHere is the station.\n"
        ),
    )
    .unwrap();
    let mut inspector = Inspector::default();
    let local = local::find(&task, &mut inspector, &mut policy)
        .await
        .unwrap();
    assert!(!inspector.rejected());
    if configured {
        assert_eq!(policy.scope(false), Scope::IncludeForeign);
        assert!(!local.unwrap().matched);
        assert_eq!(policy.scope(true), Scope::HaveFallback);
    } else {
        assert!(local.is_none());
        assert_eq!(policy.scope(false), Scope::TargetOnly);
        assert_eq!(policy.transcription(true, false), Ok(()));
        assert!(
            policy
                .transcription(false, false)
                .unwrap_err()
                .contains("MYMEDIA_TRANSLATION_TOKEN")
        );
        task.auto_fill = false;
        let mut manual = Translation::new(&task);
        assert_eq!(manual.scope(false), Scope::IncludeForeign);
        assert!(
            !local::find(&task, &mut inspector, &mut manual)
                .await
                .unwrap()
                .unwrap()
                .matched
        );
        task.auto_fill = true;
    }
    fs::write(
        video.with_extension("zh-CN.srt"),
        "1\n00:00:01,000 --> 00:00:02,000\n请在这里等我。\n",
    )
    .unwrap();
    let native = local::find(&task, &mut inspector, &mut policy)
        .await
        .unwrap()
        .unwrap();
    assert!(native.matched);
    assert_eq!(native.cues[0].text, "请在这里等我。");
}

#[test]
fn transcribe_only_reports_whisper_progress() {
    assert_eq!(
        whisper_percent(b"whisper_print_progress_callback: progress =   5%\n"),
        Some(5)
    );
    assert_eq!(whisper_percent(b"whisper: progress = 100%\r\n"), Some(100));
    for line in [
        "full: progress = 101%",
        "model: 6%",
        "progress = 23%",
        "log: progress = 2% extra",
    ] {
        assert_eq!(whisper_percent(line.as_bytes()), None);
    }
}
