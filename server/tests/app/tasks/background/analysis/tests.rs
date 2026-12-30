use super::{File, Task, analyze, analyze_with_captions, compare, protect_tail};
use crate::media::{segments::fingerprint, version};
use serde_json::json;
use std::{env, fmt::Write, fs, process::Command, sync::atomic::AtomicU64, thread};
use tempfile::tempdir;

fn clock(seconds: usize) -> String {
    format!("0:{:02}:{:02}.00", seconds / 60, seconds % 60)
}

#[tokio::test]
async fn parallel_caption_windows_preserve_absolute_times_and_do_not_skip_story() {
    if env::var_os("MYMEDIA_ANALYSIS_TEST_CHILD").is_none() {
        let dir = tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir(root.join("data")).unwrap();
        fs::create_dir(root.join("media")).unwrap();
        assert!(
            Command::new(env::current_exe().unwrap())
                .args(["--exact", thread::current().name().unwrap()])
                .env("MYMEDIA_ANALYSIS_TEST_CHILD", "1")
                .env("MYMEDIA_DATA_DIR", root.join("data"))
                .env("MYMEDIA_MEDIA_ROOT", root.join("media"))
                .status()
                .unwrap()
                .success()
        );
        return;
    }
    let root = tempfile::tempdir_in(crate::infrastructure::db::media()).unwrap();
    let ass = root.path().join("captions.ass");
    let mkv = root.path().join("episode.mkv");
    let mut cues = String::from(
        "[Script Info]\nScriptType: v4.00+\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
    );
    for (base, kind) in [(10, "OP"), (400, "ED")] {
        for start in (base..base + 72).step_by(6) {
            for lang in ["C", "J"] {
                writeln!(
                    cues,
                    "Dialogue: 0,{},{},{kind}{lang},,0,0,0,,line",
                    clock(start),
                    clock(start + 6)
                )
                .unwrap();
            }
        }
        writeln!(
            cues,
            "Dialogue: 0,{},{},Default,,0,0,0,,story",
            clock(base + 73),
            clock(base + 75)
        )
        .unwrap();
    }
    fs::write(&ass, cues).unwrap();
    assert!(
        Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=s=32x32:r=1:d=500",
                "-i"
            ])
            .arg(ass)
            .args(["-c:v", "ffv1", "-c:s", "copy"])
            .arg(&mkv)
            .status()
            .unwrap()
            .success()
    );
    let file = |number: &str| File {
        id: number.into(),
        number: number.into(),
        root: root.path().to_str().unwrap().into(),
        path: mkv.to_str().unwrap().into(),
        version: format!("{}:fixture", version(&mkv.metadata().unwrap())),
        duration: 500.,
    };
    let current = file("1");
    let other = file("x");
    assert!(
        fingerprint::samples("playlist.m3u8", 0., 1., false)
            .await
            .is_none()
    );
    let marks = fingerprint::caption_themes(&current.path, current.duration).await;
    assert_eq!(marks.len(), 2, "{marks:?}");
    assert_eq!(marks[0]["start"], 10.);
    assert_eq!(marks[1]["start"], 400.);
    assert_eq!(marks[1]["end"], 472.);
    for mut mark in [json!({}), json!({"start":10,"end":20})] {
        protect_tail(&current, &other, &mut mark).await;
        assert!(mark.get("manualOnly").is_none());
    }
    let mut ed = marks[1].clone();
    protect_tail(&current, &other, &mut ed).await;
    assert_eq!(ed["manualOnly"], true);
    let mut task = Task {
        lease: String::new(),
        files: Some(vec![]),
        previous: None,
    };
    let count = AtomicU64::new(0);
    assert!(analyze(&task, &count).await.is_none());
    assert!(analyze_with_captions(&task, &count).await.is_none());
    task.files = Some(vec![current, other]);
    let (_, detected) = analyze_with_captions(&task, &count).await.unwrap();
    assert_eq!(detected, marks);
    fs::remove_file(&mkv).unwrap();
    let files = task.files.as_ref().unwrap();
    assert!(compare([&files[0], &files[1]], None).await.is_none());
    assert!(analyze_with_captions(&task, &count).await.is_none());
}
