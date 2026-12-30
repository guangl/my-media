use super::{Lookup, decode, export, export_selected};
use crate::infrastructure::rpc::mymedia::subtitles::v1::{LookupResponse, Track};
use crate::{
    infrastructure::db,
    media::version,
    subtitles::{
        Task,
        process::{timing::Inspector, translation::early},
    },
};
use serde_json::json;
use std::{env, fs, path::Path};
use subtitle_core::{
    Cue,
    search::{Fingerprints, Host, Resolver},
    timing::review::{Audio, Check, Mode, Translation},
};
use tempfile::tempdir_in;
use uuid::Uuid;

#[test]
fn rejects_oversized_malformed_or_untrusted_remote_candidates() {
    let track = Track {
        label: "zh".into(),
        matched: true,
        source: "test".into(),
        srt: "1\n00:00:00,000 --> 00:00:01,000\n你好".into(),
        ..Default::default()
    };
    let response = |candidates| LookupResponse {
        candidates,
        ..Default::default()
    };
    assert!(
        decode(LookupResponse {
            translated: true,
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        decode(LookupResponse {
            written: "unexpected.srt".into(),
            ..Default::default()
        })
        .is_err()
    );
    let good = decode(response(vec![track.clone()])).unwrap();
    assert_eq!(good[0].cues[0].text, "你好");
    assert!(decode(response(vec![track.clone(); 4])).is_err());
    for bad in [
        Track {
            label: String::new(),
            ..track.clone()
        },
        Track {
            label: "x".repeat(65),
            ..track.clone()
        },
        Track {
            label: "a\nb".into(),
            ..track.clone()
        },
        Track {
            source: "x".repeat(121),
            ..track.clone()
        },
        Track {
            source: "abc\n".into(),
            ..track.clone()
        },
        Track {
            srt: "?".into(),
            ..track.clone()
        },
        Track {
            srt: "x".repeat(4 * 1024 * 1024 + 1),
            ..track
        },
    ] {
        assert!(decode(response(vec![bad])).is_err());
    }
}

#[test]
fn only_the_host_publishes_a_scoped_copy_without_overwriting() {
    let dir = tempfile::tempdir().unwrap();
    assert!(export(Path::new("relative"), "key", "test").is_err());
    export(dir.path(), "../unsafe", "original").unwrap();
    assert!(export(dir.path(), "../unsafe", "replace").is_err());
    let files: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
    assert_eq!(files.len(), 1);
    assert_eq!(
        fs::read_to_string(files[0].as_ref().unwrap().path()).unwrap(),
        "original"
    );
}

#[tokio::test]
#[ignore = "requires the disposable database, audio and local recognizer fixture in tests/host_regressions.py"]
async fn review_keeps_audio_local_and_blocks_lookup_and_export_after_replacement() {
    let url = env::var("MYMEDIA_TEST_DATABASE_URL").unwrap();
    assert!(url.rsplit('/').next().unwrap().starts_with("mymedia_test"));
    let pool = db::pool(url);
    let root = env::var("MYMEDIA_MEDIA_ROOT").unwrap();
    let dir = tempdir_in(&root).unwrap();
    let video = dir.path().join("review.mkv");
    fs::copy(Path::new(&root).join("review.mkv"), &video).unwrap();
    let mut task: Task = serde_json::from_value(json!({
        "item_id":Uuid::new_v4().to_string(), "kind":"movie","file_id":"", "language":"zh-CN",
        "auto_fill":true,"review":true,"root":root,"path":video,"duration":2.0,
        "lease":Uuid::new_v4().to_string(),"version":format!("{}:0",version(&video.metadata().unwrap()))
    }))
    .unwrap();
    assert!(task.valid());
    let mut policy = Translation::new(Some("translation unavailable"));
    let mut inspector = Inspector::default();
    let mut export_track = false;
    let input = || Fingerprints {
        open_hash: "test".into(),
        shooter_hash: String::new(),
        size: 123,
    };
    let mut host = Lookup {
        pool: &pool,
        task: &task,
        inspector: &mut inspector,
        endpoint: None,
        export_selected: &mut export_track,
        policy: &mut policy,
    };
    assert!(host.lookup(input(), true).await.unwrap().is_empty());
    assert!(host.archive_metadata(false).await.unwrap().is_none());
    assert!(!host.accepts(false));
    assert!(host.accepts(true));
    assert!(host.can_verify_japanese().await);
    let (model, architecture) = task.model(true).await.unwrap();
    assert_eq!(architecture, "tiny");
    for (mode, first) in [(Mode::Japanese, "あ"), (Mode::Chinese, "你")] {
        let clip = task.recognize(0, &model, architecture, mode).await.unwrap();
        assert_eq!(clip.words[0].text, first);
        assert_eq!(clip.words[0].onset, 250);
    }
    assert_eq!(
        export_selected(&task, "review").await,
        Err(subtitle_core::providers::REJECTED)
    );
    let cues = vec![Cue {
        start: 0,
        end: 500,
        text: "字幕".into(),
    }];
    let track = Lookup::track(
        cues,
        Check {
            offset: 125,
            detail: "verified",
        },
        true,
    );
    assert!(track.matched);
    assert_eq!(track.check.offset, 125);
    task.review = false;
    fs::write(&video, b"replacement").unwrap();
    assert!(!task.valid());
    let mut stale = Lookup {
        pool: &pool,
        task: &task,
        inspector: &mut inspector,
        endpoint: None,
        export_selected: &mut export_track,
        policy: &mut policy,
    };
    for original in [false, true] {
        assert!(stale.inspect_private(original, &track.cues).await.is_err());
    }
    assert!(stale.lookup(input(), true).await.unwrap().is_empty());
    assert!(
        task.recognize(0, &model, architecture, Mode::Japanese)
            .await
            .is_none()
    );
    assert_eq!(
        export_selected(&task, "stale").await,
        Err(subtitle_core::providers::REJECTED)
    );
}

#[tokio::test]
#[ignore = "requires the translation peer and private caption settings in tests/host_regressions.py"]
async fn early_translation_rechecks_subscription_permission_before_sending() {
    let root = env::var("MYMEDIA_MEDIA_ROOT").unwrap();
    let dir = tempdir_in(root).unwrap();
    let path = dir.path().to_str().unwrap();
    let marker = dir.path().join(".media-subscriptions-root");
    let mut lines = [Cue {
        start: 0,
        end: 500,
        text: "Welcome home.".into(),
    }];
    assert!(early(path, "zh-CN", &mut lines).await.is_err());
    assert_eq!(lines[0].text, "Welcome home.");
    fs::write(&marker, b"").unwrap();
    early(path, "zh-CN", &mut lines).await.unwrap();
    assert_eq!(lines[0].text, "欢迎回家。");
    fs::remove_file(marker).unwrap();
    lines[0].text = "Goodbye.".into();
    assert!(early(path, "zh-CN", &mut lines).await.is_err());
    assert_eq!(lines[0].text, "Goodbye.");
}
