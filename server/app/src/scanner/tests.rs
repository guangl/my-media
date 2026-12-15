use super::{Known, check_missing, version};
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use tempfile::tempdir;

fn candidate(path: &Path, fingerprint: String) -> HashMap<String, Known> {
    let path = path.to_str().unwrap().to_owned();
    let item = Known {
        id: "episode".into(),
        path: path.clone(),
        fingerprint,
        missing: false,
        held: false,
        retry_probe: false,
    };
    HashMap::from([(path, item)])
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
    assert!(check_missing(root, candidate(&path, fp), 10).unwrap().1);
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
    let (ids, held) = check_missing(root, candidate(&path, fp), 10).unwrap();
    assert_eq!(ids, ["episode"]);
    assert!(!held);
}
