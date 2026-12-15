use super::{
    Action,
    disk::{check_alias, directory, relocate},
    duplicates::compare_tracks,
};
use serde_json::json;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::symlink;
use tempfile::tempdir;

#[test]
fn rejects_aliases_before_changing_a_shared_inode() {
    let dir = tempdir().unwrap();
    let first = dir.path().join("first.mp4");
    let alias = dir.path().join("second.mp4");
    let copy = dir.path().join("copy.mp4");
    fs::write(&first, b"movie").unwrap();
    fs::hard_link(&first, &alias).unwrap();
    fs::copy(&first, &copy).unwrap();
    let first = first.metadata().unwrap();
    let alias = alias.metadata().unwrap();
    let copy = copy.metadata().unwrap();

    for action in [Action::Delete, Action::Link, Action::Move] {
        let mut seen = HashSet::new();
        check_alias(action, &mut seen, &first).unwrap();
        check_alias(action, &mut seen, &copy).unwrap();
        assert!(check_alias(action, &mut seen, &alias).is_err());
    }
    let mut seen = HashSet::new();
    check_alias(Action::Copy, &mut seen, &first).unwrap();
    check_alias(Action::Copy, &mut seen, &alias).unwrap();
}

#[test]
fn restores_a_replacement_instead_of_unlinking_it() {
    let root = tempdir().unwrap();
    let path = root.path().canonicalize().unwrap();
    let parent = directory(&path).unwrap();
    let src = path.join("film");
    fs::write(&src, b"original").unwrap();
    let before = src.metadata().unwrap();
    fs::rename(&src, path.join("moved")).unwrap();
    fs::write(&src, b"new file").unwrap();
    let rename = || {
        relocate(
            &parent,
            OsStr::new("film"),
            &parent,
            OsStr::new("stage"),
            &before,
        )
    };
    assert!(rename().is_err());
    assert_eq!(fs::read(&src).unwrap(), b"new file");
    assert!(!path.join("stage").exists());
    fs::write(path.join("stage"), b"occupied").unwrap();
    assert!(rename().is_err());
    assert_eq!(fs::read(path.join("stage")).unwrap(), b"occupied");
    assert_eq!(fs::read(&src).unwrap(), b"new file");
}

#[test]
fn keeps_the_open_parent_when_an_ancestor_becomes_a_symlink() {
    let root = tempdir().unwrap();
    let path = root.path().canonicalize().unwrap();
    let src = path.join("folder/child");
    let outside = path.join("other/child");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(src.join("film"), b"original").unwrap();
    fs::write(outside.join("film"), b"unrelated").unwrap();
    let before = src.join("film").metadata().unwrap();
    let parent = directory(&src).unwrap();
    fs::rename(path.join("folder"), path.join("previous")).unwrap();
    symlink(path.join("other"), path.join("folder")).unwrap();
    assert!(directory(&src).is_err());
    relocate(
        &parent,
        OsStr::new("film"),
        &parent,
        OsStr::new("stage"),
        &before,
    )
    .unwrap();
    assert_eq!(
        fs::read(path.join("previous/child/stage")).unwrap(),
        b"original"
    );
    assert_eq!(fs::read(outside.join("film")).unwrap(), b"unrelated");
    assert!(!outside.join("stage").exists());
}

#[test]
fn compares_distinct_track_labels_per_file_and_flags_older_scans() {
    let mut files = [
        json!({"info":{"trackLabels":["音轨 aac","音轨 aac","内封字幕 ass"],"sidecar":"unknown"}}),
        json!({"info":{"trackLabels":["内封字幕 ass"],"sidecar":"unknown"}}),
        json!({"info":null}),
    ];
    compare_tracks(&mut files);
    assert_eq!(files[0]["warnings"], json!(["本组仅此文件标有音轨 aac"]));
    assert_eq!(files[1]["warnings"], json!([]));
    assert_eq!(
        files[2]["warnings"],
        json!(["缺少轨道明细，请先核对原文件"])
    );
}
