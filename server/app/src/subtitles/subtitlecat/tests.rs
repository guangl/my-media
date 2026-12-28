use super::{
    ORIGIN, candidates, identifier, links, matches, opt_in, pages, paired, plausible, source_url,
    translation,
};
use crate::{media::version, subtitles::Task};
use serde_json::json;
use std::{env, fs, path::Path, process::Command, thread};
use subtitle_core::Cue;
use tempfile::{tempdir, tempdir_in};

#[test]
fn only_unambiguous_flat_numbers_can_be_looked_up() {
    for file in [
        "TST-001.mkv",
        "tst-001 [1080p].mp4",
        "[example.org]@tst-001.mov",
    ] {
        assert_eq!(identifier(Path::new(file)).as_deref(), Some("TST-001"));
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
        assert_eq!(identifier(Path::new(file)), None, "{file}");
    }
}

#[test]
fn limits_the_origin_and_accepts_only_a_single_clean_filename() {
    for bad in [
        "//outside.invalid/subs/1/TST-001.html",
        "https://www.subtitlecat.com.evil/subs/1/test.html",
        "https://www.subtitlecat.com@outside.invalid/subs/1/test.html",
        "http://www.subtitlecat.com/subs/1/test.html",
        "/subs/1/..",
        "subs/10/%2E%2e",
        "subs/2/a%2fb",
        "subs/5/a%5Cb",
        "/subs/3/a%252fb",
        "/subs/2/a/../b",
        "/subs/1/%09foo",
        "/subs/1/foo?bar",
        "subs/1/a#b",
        "subs/1/a%3fb",
        "subs/1/abc%ff",
        "/subs/a1/test.html",
        "/subs/1/%",
        "subs/2/%20",
    ] {
        assert!(source_url(bad).is_none(), "{bad}");
    }
    for prefix in ["", "/", &format!("{ORIGIN}/")] {
        assert_eq!(
            source_url(&format!("{prefix}subs/4/test.html"))
                .unwrap()
                .as_str(),
            format!("{ORIGIN}/subs/4/test.html")
        );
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
    let found = pages(page.as_bytes(), "TST-001").unwrap();
    assert_eq!(found.len(), 3);
    for (item, version) in found.iter().zip(['a', 'b', 'c']) {
        assert!(item.path().ends_with(&format!("Tst-001-{version}.html")));
    }
    assert!(pages(&[255], "TST-001").is_err());
    assert!(!matches("TST-001 ALT002", "TST-001"));
    assert!(!matches("FC2-PPV-123", "PPV-123"));
}

#[test]
fn download_links_require_the_same_edition_even_when_language_folders_differ() {
    let page = source_url("/subs/100/site%40TST-001%28v1%20english%29.html").unwrap();
    let ja = r#"<a id="download_ja" href="/subs/300/site@TST-001(v1 english)-ja.srt"></a>"#;
    let zh = r#"<a id="download_zh-CN" href="/subs/500/site@TST-001(v1 english)-zh-CN.srt"></a>"#;
    // A target-only edition may be cached but must not pass as a verified pair.
    let (original, target) = candidates(zh.as_bytes(), &page, "zh-CN").unwrap();
    assert!(original.is_none() && target.is_some());
    assert!(links(zh.as_bytes(), &page, "zh-CN").is_err());
    let other = zh.replace("v1", "v2");
    assert!(
        candidates(other.as_bytes(), &page, "zh-CN")
            .unwrap()
            .1
            .is_none()
    );
    let good = format!("{ja}{zh}");
    assert!(links(good.as_bytes(), &page, "zh-CN").unwrap().1.is_some());
    assert!(links(good.as_bytes(), &page, "zh-TW").unwrap().1.is_none());
    assert!(links(good.as_bytes(), &page, "ja").unwrap().1.is_none());
    for wrong in [
        zh.replace("v1", "v2"),
        zh.replace("-zh-CN.srt", "-en.srt"),
        format!("{zh}{zh}"),
    ] {
        assert!(
            links(format!("{ja}{wrong}").as_bytes(), &page, "zh-CN")
                .unwrap()
                .1
                .is_none()
        );
    }
    for bad in [
        zh.to_owned(),
        format!("{ja}{ja}"),
        ja.replace("TST-001", "TST-002"),
    ] {
        assert!(links(bad.as_bytes(), &page, "zh-CN").is_err());
    }
}

#[test]
fn a_translation_cannot_inherit_evidence_from_a_different_timeline() {
    let line = |start, end| Cue {
        start,
        end,
        text: String::new(),
    };
    let source = [line(0, 1200), line(1200, 2500)];
    assert!(paired(&source, &source));
    assert!(!paired(&source, &source[1..]));
    assert!(!paired(&source, &[line(0, 1201), line(1200, 2500)]));
    assert!(!paired(&source, &[line(0, 1200), line(1201, 2500)]));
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

#[test]
fn same_timestamps_require_real_target_language_dialogue_across_the_track() {
    let track = |text: &str| -> Vec<Cue> {
        (0..90)
            .map(|n| Cue {
                start: n * 2000,
                end: n * 2000 + 1000,
                text: text.to_owned(),
            })
            .collect()
    };
    let japanese = track("今日は晴れですね。");
    let mut chinese = track("今天天气很好。");
    assert!(plausible(&japanese, "ja"));
    assert!(translation(&japanese, &chinese, "zh-CN"));
    assert!(!translation(&japanese, &japanese, "zh-CN"));
    for c in &mut chinese[30..60] {
        c.text = "A sunny day".into();
    }
    assert!(!translation(&japanese, &chinese, "zh-CN"));
    let mut sparse = track("A sunny day");
    for n in [0, 30, 60] {
        sparse[n].text = "中文字幕".into();
    }
    assert!(!translation(&japanese, &sparse, "zh-CN"));
    let same = track("東京京都観光案内");
    assert!(!translation(&same, &same, "zh-CN"));
}
