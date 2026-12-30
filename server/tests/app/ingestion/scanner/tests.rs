use super::monitor::{managed_id, permission_failure};
use super::reconciliation::quality_backup;
use super::{Known, arrival, check_missing, imports, timing};
use crate::media::captions::{TimingProof, index, managed_dir, merge_managed};
use crate::media::files::{File, read_error};

use crate::media::version;
use serde_json::{Value, json};

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::Path;
use tempfile::tempdir;

fn candidate(path: &Path, fingerprint: String) -> HashMap<String, Known> {
    let path = path.to_str().unwrap().to_owned();
    let item = Known {
        file_id: String::new(),
        id: "episode".into(),
        path: path.clone(),
        fingerprint,
        missing: false,
        retry_probe: false,
        embedded: false,
        duration: 0.,
    };
    HashMap::from([(path, item)])
}

#[test]
fn recognizes_only_backups_of_the_exact_previous_file() {
    let dir = tempdir().unwrap();
    let video = dir.path().join("film.mkv");
    fs::write(&video, b"old").unwrap();
    let prior = format!("{}:0", version(&video.metadata().unwrap()));
    let backup = dir
        .path()
        .join(".quality-upgrade-0123456789abcdef0123456789abcdef.bak");
    fs::copy(&video, &backup).unwrap();
    assert!(!quality_backup(&video, &prior));
    fs::remove_file(&backup).unwrap();
    symlink(&video, &backup).unwrap();
    assert!(!quality_backup(&video, &prior));
    fs::remove_file(&backup).unwrap();
    fs::hard_link(&video, &backup).unwrap();
    fs::remove_file(&video).unwrap();
    fs::write(&video, b"new").unwrap();
    assert!(quality_backup(&video, &prior));
    fs::rename(&backup, backup.with_extension("replaced")).unwrap();
    assert!(quality_backup(&video, &prior));
    assert!(!quality_backup(&video, "legacy:kind"));
}

#[test]
fn schedules_a_fresh_sidecar_once_when_it_can_be_imported() {
    assert_eq!(imports::stability_delay(0), Some(45));
    assert_eq!(imports::stability_delay(17), Some(28));
    assert_eq!(imports::stability_delay(44), Some(5));
    assert_eq!(imports::stability_delay(45), None);
    assert_eq!(imports::stability_delay(u64::MAX), None);
}

#[test]
fn only_new_or_replaced_media_counts_as_an_arrival() {
    let mut known = candidate(Path::new("movie.mp4"), "file:0".into());
    let row = known.get_mut("movie.mp4").unwrap();
    assert!(arrival(None, false, "file"));
    assert!(!arrival(None, true, "file"));
    assert!(arrival(Some(row), false, "replacement"));
    assert!(!arrival(Some(row), false, "file"));
    row.fingerprint = "file:180".into();
    assert!(!arrival(Some(row), false, "file"));
    row.fingerprint = "legacy:kind".into();
    assert!(!arrival(Some(row), false, "file"));
}

#[test]
fn rejects_missing_episode_on_detached_submount_but_allows_remount() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let mount = root.join("shows");
    fs::create_dir(&mount).unwrap();
    let path = mount.join("season/episode.mp4");
    let old_device = mount.metadata().unwrap().dev() ^ 1;
    let fp = format!("{old_device}:1:42:0:0:0:0:0");
    assert!(check_missing(root, candidate(&path, fp.clone()), 10).is_err());

    fs::create_dir(mount.join("season")).unwrap();
    fs::write(&path, b"restored").unwrap();
    // A present file excluded by a rule still requires manual confirmation.
    assert_eq!(
        check_missing(root, candidate(&path, fp), 10)
            .unwrap()
            .protected,
        ["episode"]
    );
}

#[test]
fn accepts_missing_subdirectory_on_original_device() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let season = root.join("season");
    fs::create_dir(&season).unwrap();
    let path = season.join("episode.mp4");
    fs::write(&path, b"episode").unwrap();
    let fp = format!("{}:0", version(&path.metadata().unwrap()));
    fs::remove_dir_all(season).unwrap();
    let missing = check_missing(root, candidate(&path, fp), 10).unwrap();
    assert_eq!(missing.absent, ["episode"]);
    assert!(missing.protected.is_empty());
}

#[test]
fn denied_watch_does_not_trigger_global_rescan() {
    let path = Path::new("/media/library/private");
    let denied = notify::Error::io(ErrorKind::PermissionDenied.into()).add_path(path.into());
    assert!(permission_failure(&denied));
    assert!(!permission_failure(&notify::Error::io(
        ErrorKind::Other.into()
    )));
    assert_eq!(
        read_error(path, ErrorKind::PermissionDenied),
        "无权读取 /media/library/private，请检查媒体目录权限"
    );
}

#[test]
fn rechecks_deleted_extras_separately_from_existing_exclusions() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let fp = format!("{}:0", version(&root.metadata().unwrap()));
    let excluded = root.join("skip.mp4");
    fs::write(&excluded, b"still here").unwrap();
    let mut known = candidate(&excluded, fp.clone());
    for n in 0..14 {
        let mut extra = candidate(&root.join(format!("Extras/{n}.mp4")), fp.clone());
        for row in extra.values_mut() {
            row.missing = true;
            row.id = n.to_string();
        }
        known.extend(extra);
    }
    let missing = check_missing(root, known, 5174).unwrap();
    assert_eq!(missing.absent.len(), 14);
    assert_eq!(missing.protected, ["episode"]);
    let mass = check_missing(root, candidate(&root.join("gone.mp4"), fp), 2).unwrap();
    assert_eq!(mass.protected, ["episode"]);
}

#[test]
fn managed_subtitles_require_real_file_directories_and_preserve_chinese() {
    let root = tempdir().unwrap();
    let id = "00000000-0000-0000-0000-000000000001";
    assert!(managed_dir(root.path(), "../outside", true).is_none());
    let other = tempdir().unwrap();
    symlink(other.path(), root.path().join(id)).unwrap();
    assert!(managed_dir(root.path(), id, false).is_none());
    assert!(managed_dir(root.path(), id, true).is_none());
    let dir = managed_dir(root.path(), "00000000-0000-0000-0000-000000000002", true).unwrap();
    let mut status = HashMap::new();
    fs::write(dir.join("en.srt"), "English").unwrap();
    fs::write(dir.join("zh.srt"), "").unwrap();
    symlink(dir.join("en.srt"), dir.join("zh.ass")).unwrap();
    merge_managed(&mut status, "show", &dir, "en-US");
    assert_eq!(status["show"].sidecar, Some("no"));
    assert!(status["show"].target);
    fs::write(dir.join("zh-Hant.ass"), "中文").unwrap();
    merge_managed(&mut status, "show", &dir, "en-US");
    assert_eq!(status["show"].sidecar, Some("yes"));
    fs::remove_file(dir.join("zh-Hant.ass")).unwrap();
    merge_managed(&mut status, "show", &dir, "en-US");
    assert_eq!(status["show"].sidecar, Some("yes"));
}

#[test]
fn routes_managed_directory_and_file_events_without_requiring_the_path_to_exist() {
    let root = Path::new("/data/shared/subtitles/active");
    let id = "00000000-0000-0000-0000-000000000001";
    assert_eq!(managed_id(root, &root.join(id)), Some(id));
    assert_eq!(managed_id(root, &root.join(id).join("zh.ass")), Some(id));
    assert_eq!(managed_id(root, &root.join("zh.ass")), None);
    assert_eq!(
        managed_id(root, &Path::new("/data/subtitles").join(id)),
        None
    );
    assert_eq!(managed_id(root, root), None);
}

#[test]
fn simplifies_only_dialogue_and_preserves_style_names_and_times() {
    let head = "Style: 學校\r\nDialogue: 0,0:00:00.00,0:00:01.00,學校,,0,0,0,,{\\fn學校}";
    assert_eq!(
        subtitle_core::captions::simplified(&format!("{head}歡迎來到學校,謝謝\r\n"), true),
        format!("{head}欢迎来到学校,谢谢\r\n")
    );
    assert_eq!(
        subtitle_core::captions::simplified("<i>電車</i>\n", false),
        "<i>电车</i>\n"
    );
}

#[test]
fn archives_only_unchanged_outputs_for_previous_languages() {
    let original = b"original";
    let hash = blake3::hash(original).to_hex();
    let generated = json!({"tag":"zh", "digest":hash.as_str()});
    let name = format!("import-{}.zh-Hans.ass", &hash[..16]);
    assert!(imports::owned(
        &name,
        original,
        "en-US",
        false,
        &Value::Null
    ));
    assert!(!imports::owned(
        &name,
        b"edited",
        "en-US",
        true,
        &Value::Null
    ));
    assert!(!imports::owned(
        &name,
        original,
        "zh-CN",
        true,
        &Value::Null
    ));
    assert!(!imports::owned(
        "manual.zh.ass",
        original,
        "en-US",
        true,
        &generated
    ));
    assert!(!imports::owned(
        &format!("import-{}.zh-CN.ass", &hash[..16]),
        original,
        "en-US",
        true,
        &generated
    ));
    assert!(imports::owned(
        "mymedia.zh.srt",
        original,
        "en-US",
        true,
        &generated
    ));
    assert!(!imports::owned(
        "mymedia.zh.srt",
        original,
        "en-US",
        false,
        &generated
    ));
    assert!(!imports::owned(
        "mymedia.zh.srt",
        b"edited",
        "en-US",
        true,
        &generated
    ));
    assert!(!imports::owned(
        "mymedia.ja.srt",
        original,
        "en-US",
        true,
        &generated
    ));
    assert!(!imports::owned(
        "mymedia.zh.srt",
        original,
        "en-US",
        true,
        &Value::Null
    ));
}

#[tokio::test]
async fn checked_imports_require_valid_subrip_cues_before_suppressing_a_fill() {
    let root = tempdir().unwrap();
    let folder = root.path().canonicalize().unwrap();
    let video = File {
        path: folder.join("Film.mp4").to_str().unwrap().to_owned(),
        version: String::new(),
        bytes: 1,
    };
    let sidecar = folder.join("Film.eng.srt");
    let good = "1\n00:00:00,000 --> 00:00:01,000\nHello\n";
    for (text, available) in [
        (good, true),
        ("not an SRT", false),
        ("1\n00:00:00,000 --> 00:00:01,000\n误标为英语\n", false),
        ("1\n00:00:00,000 --> 00:00:08,000\nHello\n", false),
        ("1\n00:00:02,000 --> 00:00:01,000\nHello\n", false),
        ("1\n00:00:00,000 --> 00:00:01,000\n\n", false),
    ] {
        fs::write(&sidecar, text).unwrap();
        let mut scanned = index(
            std::slice::from_ref(&video),
            vec![sidecar.clone()],
            &mut vec![],
            "en-GB",
            true,
        );
        assert!(!scanned[&video.path].target);
        imports::confirm(&mut scanned, &video.path, false, 2., "en-GB", false)
            .await
            .unwrap();
        assert_eq!(scanned[&video.path].target, available);
        assert_eq!(scanned[&video.path].sidecar, Some("no"));
        assert_eq!(fs::read_to_string(&sidecar).unwrap(), text);
    }
    let mut scanned = index(
        std::slice::from_ref(&video),
        vec![sidecar],
        &mut vec![],
        "en-US",
        true,
    );
    imports::confirm(&mut scanned, &video.path, true, 2., "en-US", false)
        .await
        .unwrap();
    assert!(scanned[&video.path].target);
}

#[test]
fn managed_files_do_not_satisfy_a_different_target_or_replace_manual_edits() {
    let dir = tempdir().unwrap();
    let stale = dir.path().join("import-0123456789abcdef.zh-Hans.ass");
    fs::write(&stale, "测试").unwrap();
    let manual = dir.path().join("manual.zh-Hans.ass");
    fs::write(&manual, "手动").unwrap();
    let mut inventory = HashMap::new();
    merge_managed(&mut inventory, "film", dir.path(), "en-GB");
    assert_eq!(inventory["film"].sidecar, Some("yes"));
    assert!(!inventory["film"].target);
    assert_eq!(inventory["film"].obsolete, [stale]);
    fs::write(dir.path().join("mymedia.en.srt"), "English").unwrap();
    let mut inventory = HashMap::new();
    merge_managed(&mut inventory, "film", dir.path(), "en-GB");
    assert_eq!(inventory["film"].sidecar, Some("yes"));
    assert!(inventory["film"].target);
    assert_eq!(fs::read_to_string(manual).unwrap(), "手动");
}

#[tokio::test]
async fn timing_source_requires_a_single_complete_track_and_a_new_arrival() {
    let root = tempdir().unwrap();
    let dir = root.path().canonicalize().unwrap();
    let video = |ext: &str| File {
        path: dir.join(format!("Film.{ext}")).to_str().unwrap().to_owned(),
        version: String::new(),
        bytes: 1,
    };
    let bytes = b"1\r\n00:00:00,000 --> 00:00:01,000\r\nGood morning.\r\n";
    let expected = blake3::hash(bytes).to_hex().to_string();
    for (suffixes, new, embedded, unique, eligible) in [
        ("en.srt", true, false, true, true),
        ("sdh.eng.srt", true, false, true, true),
        ("en.srt ja.srt", true, false, true, true),
        ("en.srt eng.srt", true, false, true, false),
        ("en.srt eng.ass", true, false, true, false),
        ("en.srt eng.sup", true, false, true, false),
        ("en.forced.srt", true, false, true, false),
        ("en.commentary.srt", true, false, true, false),
        ("en.srt", false, false, true, false),
        ("en.srt", true, true, true, false),
        ("en.srt", true, false, false, false),
        ("srt", true, false, true, false),
    ] {
        let files = if unique {
            vec![video("mp4")]
        } else {
            vec![video("mp4"), video("mkv")]
        };
        let paths = suffixes
            .split_whitespace()
            .map(|suffix| {
                let path = dir.join(format!("Film.{suffix}"));
                fs::write(&path, bytes).unwrap();
                path
            })
            .collect();
        let mut inventory = index(&files, paths, &mut vec![], "en-US", true);
        let actual = imports::confirm(&mut inventory, &files[0].path, embedded, 2., "en-US", new)
            .await
            .unwrap();
        assert_eq!(
            actual.as_deref(),
            eligible.then_some(expected.as_str()),
            "{suffixes}"
        );
    }
}

#[test]
fn retires_only_the_verified_import_after_retiming() {
    let root = tempdir().unwrap();
    let dir = root.path().canonicalize().unwrap();
    let archive = dir.join("original");
    let active = dir.join("active");
    fs::create_dir(&archive).unwrap();
    fs::create_dir(&active).unwrap();
    let video = dir.join("Film.mp4");
    fs::write(&video, "movie").unwrap();
    let fingerprint = format!("{}:0", version(&video.metadata().unwrap()));
    let original = "1\n00:00:00,000 --> 00:00:01,000\n歡迎來到學校\n";
    let converted = original.replace("歡迎來到學校", "欢迎来到学校");
    let corrected = converted.replace(",000", ",500");
    let source = archive.join("Film.zh-TW.srt");
    let generated = active.join("mymedia.zh.srt");
    let name = imports::import_name(converted.as_bytes(), "zh-CN", false, "srt");
    let imported = active.join(&name);
    let manual = active.join("custom.zh.srt");
    fs::write(&source, original).unwrap();
    fs::write(&imported, &converted).unwrap();
    fs::write(&manual, &converted).unwrap();
    fs::write(&generated, &corrected).unwrap();
    let record = json!({
        "tag": "zh",
        "digest": blake3::hash(corrected.as_bytes()).to_hex().as_str(),
        "timingSource": blake3::hash(original.as_bytes()).to_hex().as_str()
    });
    let proof = TimingProof::recorded("zh-CN", &record).unwrap();
    assert!(TimingProof::recorded("zh-TW", &record).is_none());
    let retire = || {
        timing::retire_verified(
            &active,
            &archive,
            video.to_str().unwrap(),
            &fingerprint,
            "zh-CN",
            &proof,
        )
    };
    let mut labels = HashMap::new();
    merge_managed(&mut labels, "film", &active, "zh-CN");
    assert!(labels["film"].check_timing_copy);
    for (file, initial) in [
        (&source, original),
        (&generated, corrected.as_str()),
        (&imported, converted.as_str()),
    ] {
        fs::write(file, "manual change").unwrap();
        assert!(retire().is_none());
        assert!(imported.exists());
        fs::write(file, initial).unwrap();
    }
    fs::remove_file(&imported).unwrap();
    symlink(&manual, &imported).unwrap();
    assert!(retire().is_none());
    fs::remove_file(&imported).unwrap();
    fs::write(&imported, &converted).unwrap();
    assert!(retire().is_some());
    assert!(!imported.exists());
    assert_eq!(fs::read_to_string(&source).unwrap(), original);
    assert_eq!(fs::read_to_string(archive.join(&name)).unwrap(), converted);
    assert_eq!(fs::read_to_string(&manual).unwrap(), converted);
    assert_eq!(fs::read_to_string(&generated).unwrap(), corrected);
    assert!(retire().is_none());
}

#[tokio::test]
async fn chinese_credits_do_not_suppress_filling_an_otherwise_english_sidecar() {
    let root = tempdir().unwrap();
    let folder = root.path().canonicalize().unwrap();
    let video = File {
        path: folder.join("Film.mp4").to_str().unwrap().to_owned(),
        version: String::new(),
        bytes: 1,
    };
    for suffix in ["zh.srt", "srt"] {
        let sidecar = folder.join(format!("Film.{suffix}"));
        for translated in [false, true] {
            let mut text = String::new();
            for i in 0..18 {
                let line = if i < 2 {
                    "本片中文字幕由翻译小组制作完成"
                } else if translated {
                    "我们准备在火车站门口见面。"
                } else {
                    "We are getting ready to meet in front of the train station."
                };
                text.push_str(&format!(
                    "{}\n00:00:{i:02},000 --> 00:00:{i:02},800\n{line}\n\n",
                    i + 1
                ));
            }
            fs::write(&sidecar, &text).unwrap();
            let mut inventory = index(
                std::slice::from_ref(&video),
                vec![sidecar.clone()],
                &mut vec![],
                "zh-TW",
                true,
            );
            let proof = imports::confirm(&mut inventory, &video.path, false, 20., "zh-TW", true)
                .await
                .unwrap();
            assert_eq!(inventory[&video.path].target, translated);
            assert_eq!(proof.is_some(), translated);
            assert_eq!(fs::read_to_string(&sidecar).unwrap(), text);
        }
    }
}

#[tokio::test]
async fn unlabelled_subrip_requires_a_unique_video_and_reliable_dialogue() {
    let root = tempdir().unwrap();
    let dir = root.path().canonicalize().unwrap();
    let video = |ext: &str| File {
        path: dir.join(format!("Film.{ext}")).to_str().unwrap().to_owned(),
        version: String::new(),
        bytes: 1,
    };
    let english = "When the sun rises in the morning, we can walk to the station together. The train should be there by the time we arrive.";
    let sidecar = dir.join("Film.srt");
    for (text, locale, seconds, unique, expected) in [
        (english, "en-US", 2., true, true),
        (english, "zh-CN", 2., true, false),
        (english, "en-US", 0.4, true, false),
        (english, "en-US", 2., false, false),
        ("Hello", "en-US", 2., true, false),
        ("<i>1234</i>", "en-US", 2., true, false),
        (
            "这段对白足够长可以判断它是中文并且应该保留原来的文件",
            "zh-TW",
            2.,
            true,
            true,
        ),
    ] {
        fs::write(
            &sidecar,
            format!("1\n00:00:00,000 --> 00:00:01,000\n{text}\n"),
        )
        .unwrap();
        let mut videos = vec![video("mp4")];
        if !unique {
            videos.push(video("mkv"));
        }
        let mut imports = Vec::new();
        let mut inventory = index(&videos, vec![sidecar.clone()], &mut imports, locale, true);
        assert_eq!(imports.len(), usize::from(unique));
        imports::confirm(
            &mut inventory,
            &videos[0].path,
            false,
            seconds,
            locale,
            false,
        )
        .await
        .unwrap();
        assert_eq!(inventory[&videos[0].path].target, expected, "{locale}");
    }
}

#[test]
fn caption_publication_preserves_conflicting_and_redirected_destinations() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let target = root.join("track.srt");
    imports::publish(&target, b"manual").unwrap();
    imports::publish(&target, b"manual").unwrap();
    assert!(imports::publish(&target, b"update").is_err());
    assert!(imports::publish(&target, b"longer replacement").is_err());
    assert_eq!(fs::read(&target).unwrap(), b"manual");
    let link = root.join("link");
    symlink(&root, &link).unwrap();
    assert!(imports::publish(&link.join("new.srt"), b"content").is_err());
    assert!(!root.join("new.srt").exists());
}
