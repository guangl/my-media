use super::{
    local,
    publish::{indexed, output_path},
    resolve::translation_policy,
    timing::Inspector,
};
use crate::media::version;
use crate::subtitles::Task;
use serde_json::json;
use std::{env, fs, path::Path, process::Command, thread};
use subtitle_core::providers::{REJECTED, UNAVAILABLE};
use subtitle_core::subtitle_text;
use subtitle_core::{
    Cue,
    search::{self as discover, Provider, Scope},
};
use tempfile::tempdir;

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
    let mut policy = translation_policy(&task);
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
        let mut manual = translation_policy(&task);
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
