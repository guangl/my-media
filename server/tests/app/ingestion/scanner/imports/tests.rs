use super::{Item, archive_dir, archive_previous, import, import_name, publish};
use crate::media::{captions, version};
use serde_json::Value;
use std::{
    env, fs,
    os::unix::fs::symlink,
    process::Command,
    thread,
    time::{Duration, SystemTime},
};
use tempfile::tempdir;
use uuid::Uuid;

#[test]
fn imports_only_stable_files_and_retains_ambiguous_bitmap_tracks() {
    const CHILD: &str = "MYMEDIA_TEST_CAPTION_IMPORT";
    let Some(base) = env::var_os(CHILD) else {
        let dir = tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        fs::create_dir(base.join("data")).unwrap();
        assert!(
            Command::new(env::current_exe().unwrap())
                .args(["--exact", thread::current().name().unwrap()])
                .env(CHILD, &base)
                .env("MYMEDIA_DATA_DIR", base.join("data"))
                .status()
                .unwrap()
                .success()
        );
        return;
    };
    let base = std::path::PathBuf::from(base);
    let video = base.join("movie.mkv");
    fs::write(&video, b"video").unwrap();
    let mut item = Item {
        path: video.to_str().unwrap().into(),
        fingerprint: format!("{}:fixture", version(&video.metadata().unwrap())),
        id: Uuid::new_v4().to_string(),
        language: String::new(),
        replacement: false,
        generated: Value::Null,
        duration: 1800.,
    };
    let stable = |name: &str, bytes: &[u8]| {
        let path = base.join(name);
        fs::write(&path, bytes).unwrap();
        fs::File::open(&path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(90))
            .unwrap();
        path
    };
    let track = stable("movie.zh-cn.sup", b"bitmap");
    assert_eq!(import(&item, &track, "zh-cn.sup").unwrap(), None);
    item.language = "zh-CN".into();
    let link = base.join("link.sup");
    symlink(&track, &link).unwrap();
    for path in [
        link,
        stable("file.jpg", b"picture"),
        stable("empty.srt", b""),
    ] {
        assert_eq!(import(&item, &path, "zh").unwrap(), None);
        assert!(path.exists());
    }
    let ambiguous = stable("movie.zh.sup", b"unknown script");
    import(&item, &ambiguous, "zh.sup").unwrap();
    assert!(ambiguous.exists());
    let invalid = stable("movie.zh-cn.ass", b"only English");
    import(&item, &invalid, "zh-cn.ass").unwrap();
    assert!(invalid.exists());
    import(&item, &track, "zh-cn.sup").unwrap();
    let active = captions::active_dir(&item.id).unwrap();
    assert_eq!(fs::read(active.join("movie.zh-cn.sup")).unwrap(), b"bitmap");
    assert_eq!(
        fs::read(
            archive_dir(&item.id, false)
                .unwrap()
                .join("movie.zh-cn.sup")
        )
        .unwrap(),
        b"bitmap"
    );
    assert!(!active.join("movie.zh.sup").exists());
    assert!(!archive_previous(&item, &ambiguous).unwrap());
    let manual = active.join("manual.srt");
    fs::write(&manual, b"").unwrap();
    assert!(!archive_previous(&item, &manual).unwrap());
    fs::write(&manual, b"manual").unwrap();
    assert!(!archive_previous(&item, &manual).unwrap());
    assert!(publish(&manual, b"edited").is_err());
    assert_eq!(fs::read(manual).unwrap(), b"manual");
    let alias = base.join("alias");
    symlink(&active, &alias).unwrap();
    assert!(publish(&alias.join("new.srt"), b"new").is_err());
    assert!(!active.join("new.srt").exists());

    let invalid = stable("movie.zh-cn.srt", b"not a timed subtitle");
    assert_eq!(import(&item, &invalid, "zh-cn.srt").unwrap(), None);
    assert!(invalid.exists());
    let archive = archive_dir(&item.id, false).unwrap();
    assert!(!archive.join("movie.zh-cn.srt").exists());

    let text = b"[Events]\nDialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,Welcome";
    let caption = stable("movie.en.ass", text);
    item.language = "en".into();
    import(&item, &caption, "en.ass").unwrap();
    let name = import_name(text, "en", false, "ass");
    let managed = active.join(&name);
    assert_eq!(fs::read(&managed).unwrap(), text);
    assert!(!archive_previous(&item, &managed).unwrap());
    item.language = "zh-CN".into();
    fs::write(&managed, b"changed by user").unwrap();
    assert!(!archive_previous(&item, &managed).unwrap());
    fs::write(&managed, text).unwrap();
    let fp = std::mem::take(&mut item.fingerprint);
    assert!(!archive_previous(&item, &managed).unwrap());
    assert_eq!(fs::read(&managed).unwrap(), text);
    item.fingerprint = fp;
    assert!(archive_previous(&item, &managed).unwrap());
    assert!(!managed.exists());
    assert_eq!(fs::read(archive.join(name)).unwrap(), text);
}
