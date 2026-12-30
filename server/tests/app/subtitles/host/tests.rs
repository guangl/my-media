use super::{Local, prepare};
use crate::library::prefetch::Work;
use crate::{media::version, subtitles::Task};
use serde_json::json;
use std::{env, fs, path::Path, process::Command, thread};
use subtitle_core::discovery::Storage;
use subtitle_core::discovery::subtitlecat::{identifier, opt_in, pages};

use tempfile::{tempdir, tempdir_in};

fn matches(name: &str, code: &str) -> bool {
    subtitle_core::subtitlecat::matches(
        name,
        code,
        crate::metadata::harvest::private_number_matches,
    )
}

#[test]
fn only_unambiguous_flat_numbers_can_be_looked_up() {
    for file in [
        "TST-001.mkv",
        "tst-001 [1080p].mp4",
        "[example.org]@tst-001.mov",
    ] {
        assert_eq!(
            identifier::<Local>(Path::new(file)).as_deref(),
            Some("TST-001")
        );
    }
    for file in [
        "Holiday-2025.mp4",
        "@alex-123.mp4",
        "HD-108.mp4",
        "AVC-444.mkv",
        "TST-001 TST-002.mkv",
        "TST-001 Issue.mkv",
        "private-person-TST-001.mkv",
        "TST-001/unknown.mp4",
        "TST-001A.mp4",
        "TST-001-CD1.mp4",
        "TST-1234567.mp4",
        "第001话.mkv",
    ] {
        assert_eq!(identifier::<Local>(Path::new(file)), None, "{file}");
    }
}

#[test]
fn exact_number_must_agree_in_the_result_label_and_release_path() {
    let row = |name: &str, label: &str| {
        format!(r#"<tr><td><a href="/subs/1/{name}.html">{label}</a></td></tr>"#)
    };
    let mut list = row("TST-001", "TST-002");
    for bad in [
        "XTST-001",
        "TST-0010",
        "TST-001A",
        "TST-001_TST-002",
        "TST-001%20ALT-901",
    ] {
        list.push_str(&row(bad, "TST-001"));
        list.push_str(&row("TST-001", bad));
    }
    for version in ['a', 'a', 'b', 'c', 'd'] {
        list.push_str(&row(&format!("Tst-001-{version}"), "TST-001"));
    }
    let page = format!(
        r#"<table>{}</table><table class="sub-table">{list}</table>"#,
        row("TST-001", "TST-001")
    );
    let found = pages::<Local>(page.as_bytes(), "TST-001").unwrap();
    assert_eq!(found.len(), 3);
    for (item, version) in found.iter().zip(['a', 'b', 'c']) {
        assert!(item.path().ends_with(&format!("Tst-001-{version}.html")));
    }
    assert!(pages::<Local>(&[255], "TST-001").is_err());
    assert!(!matches("TST-001 ALT002", "TST-001"));
    assert!(!matches("FC2-PPV-123", "PPV-123"));
}

#[test]
fn private_requests_require_independent_consent_a_marked_root_and_the_current_file() {
    const CHILD: &str = "MYMEDIA_TEST_PRIVATE_SUBTITLE_CHILD";
    let Some(parent) = env::var_os(CHILD) else {
        let tmp = tempdir().unwrap();
        let parent = tmp.path().canonicalize().unwrap();
        let media = parent.join("media");
        let data = parent.join("data");
        fs::create_dir(&media).unwrap();
        fs::create_dir(&data).unwrap();
        for (auto, private, provider) in [
            ("0", "1", "1"),
            ("1", "0", "1"),
            ("1", "1", "0"),
            ("1", "1", "1"),
        ] {
            let result = Command::new(env::current_exe().unwrap())
                .args(["--exact", thread::current().name().unwrap()])
                .env(CHILD, &media)
                .env("MYMEDIA_MEDIA_ROOT", &media)
                .env("MYMEDIA_DATA_DIR", &data)
                .env("MYMEDIA_AUTO_CAPTION_REVIEW", auto)
                .env("MYMEDIA_PRIVATE_AUTO_CAPTIONS", private)
                .env("MYMEDIA_PRIVATE_SUBTITLECAT", provider)
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&result.stdout);
            assert!(result.status.success() && log.contains("1 passed"), "{log}");
        }
        return;
    };
    let enabled = [
        "MYMEDIA_AUTO_CAPTION_REVIEW",
        "MYMEDIA_PRIVATE_AUTO_CAPTIONS",
        "MYMEDIA_PRIVATE_SUBTITLECAT",
    ]
    .iter()
    .all(|v| env::var(v).as_deref() == Ok("1"));
    let isolated = tempdir_in(parent).unwrap();
    let root = isolated.path().join(".private-video");
    fs::create_dir(&root).unwrap();
    let path = root.join("TST-001.mp4");
    fs::write(&path, b"test").unwrap();
    let mut task: Task = serde_json::from_value(json!({
        "path": path,"root":root,"duration":120,"language":"zh-CN","private":true,
        "auto_fill":true,"review":false,"file_id":"", "lease":"",
        "version":format!("{}:0",version(&path.metadata().unwrap())),
    }))
    .unwrap();
    assert!(!opt_in(&task));
    fs::write(root.join(".media-subscriptions-root"), b"").unwrap();
    assert_eq!(opt_in(&task), enabled);
    task.duration = 60.;
    assert!(!opt_in(&task));
    task.duration = 120.;
    task.private = false;
    assert!(!opt_in(&task));
    task.private = true;
    task.auto_fill = false;
    assert!(!opt_in(&task));
    task.auto_fill = true;
    fs::write(&path, b"replaced file").unwrap();
    assert!(!opt_in(&task));
}

#[tokio::test]
async fn subtitle_preparation_respects_opt_in_and_candidate_limits() {
    const CHILD: &str = "MYMEDIA_SUBTITLE_STORAGE_TEST";
    let Some(root) = env::var_os(CHILD) else {
        let tmp = tempdir().unwrap();
        assert!(
            Command::new(env::current_exe().unwrap())
                .args(["--exact", thread::current().name().unwrap()])
                .env(CHILD, tmp.path())
                .env("MYMEDIA_DATA_DIR", tmp.path())
                .env("MYMEDIA_SUBSCRIPTION_PREFETCH", "1")
                .env("MYMEDIA_PRIVATE_AUTO_CAPTIONS", "0")
                .env("MYMEDIA_AUTO_SUBTITLE_SOURCES", "0")
                .env_remove("MYMEDIA_TRANSLATION_URL")
                .env_remove("MYMEDIA_TRANSLATION_TOKEN")
                .status()
                .unwrap()
                .success()
        );
        return;
    };
    let root = root.to_str().unwrap();
    let w = Work {
        kind: "movie".into(),
        provider: "tmdb".into(),
        id: "42".into(),
        library: "lib".into(),
        automatic: true,
        language: "zh-CN".into(),
        season: 0,
        root: root.into(),
    };
    assert_eq!(prepare(&w, None, 0).await.unwrap(), "未开启在线字幕");
    assert!(!Local::private_enabled(root));
    let meta = fs::metadata(root).unwrap();
    assert_eq!(Local::version(&meta), version(&meta));
    Local::store("scoped", b"subtitle").await.unwrap();
    assert_eq!(Local::read("scoped", 8).await.unwrap(), b"subtitle");
    assert!(Local::read("scoped", 7).await.is_none());
    assert!(Local::translate(root, &w.language, &mut []).await.is_err());
}
