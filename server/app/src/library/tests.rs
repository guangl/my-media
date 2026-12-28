use super::{private_subscription_root, subscription_root};
use std::{fs, os::unix::fs::symlink};

#[test]
fn only_real_non_private_subscription_mounts_enable_automatic_imports() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let marker = ".media-subscriptions-root";
    let videos = root.join("movie");
    fs::create_dir(&videos).unwrap();
    assert!(!subscription_root(&videos));
    fs::create_dir(videos.join(marker)).unwrap();
    assert!(!subscription_root(&videos));
    fs::remove_dir(videos.join(marker)).unwrap();
    fs::write(root.join("file"), []).unwrap();
    symlink(root.join("file"), videos.join(marker)).unwrap();
    assert!(!subscription_root(&videos));
    fs::remove_file(videos.join(marker)).unwrap();
    fs::write(videos.join(marker), []).unwrap();
    assert!(subscription_root(&videos));
    symlink(&videos, root.join("alias")).unwrap();
    assert!(!subscription_root(&root.join("alias")));
    let private = root.join(".private-video");
    fs::create_dir(&private).unwrap();
    fs::write(private.join(marker), []).unwrap();
    assert!(!subscription_root(&private));
    assert!(private_subscription_root(&private));
    assert!(!private_subscription_root(&videos));
    fs::remove_file(private.join(marker)).unwrap();
    symlink(videos.join(marker), private.join(marker)).unwrap();
    assert!(!private_subscription_root(&private));
}
