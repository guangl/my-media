use super::probe::hdr_format;
use super::tracks::describe;
use super::{Known, check_missing, version};
use serde_json::json;
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use tempfile::tempdir;

#[test]
fn atmos_requires_an_explicit_audio_label() {
    for audio in [
        json!({"codec_type":"audio","profile":"TrueHD + Atmos"}),
        json!({"codec_type":"audio","tags":{"title":"Dolby ATMOS"}}),
    ] {
        assert_eq!(describe(&[audio], 1.)["atmos"], "yes");
    }
    assert!(describe(&[json!({"codec_type":"audio","codec_name":"truehd","channels":8,"tags":{"title":"Atmosphere"}}),json!({"codec_type":"subtitle","tags":{"title":"Atmos"}})],1.)["atmos"].is_null());
}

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

#[test]
fn keeps_pq_distinct_from_verified_dynamic_hdr() {
    let pq = json!({"color_transfer":"smpte2084"});
    assert_eq!(hdr_format(&pq), "PQ");
    for (key, name) in [
        (json!({"dv_profile":8}), "Dolby Vision"),
        (
            json!({"side_data_type":"HDR Dynamic Metadata SMPTE2094-40 (HDR10+)"}),
            "HDR10+",
        ),
    ] {
        assert_eq!(
            hdr_format(&json!({"side_data_list":[key],"color_transfer":"smpte2084"})),
            name
        );
    }
    assert_eq!(
        hdr_format(&json!({"codec_tag_string":"dvh1"})),
        "Dolby Vision"
    );
    assert_eq!(hdr_format(&json!({"color_transfer":"arib-std-b67"})), "HLG");
    assert_eq!(hdr_format(&json!({"color_transfer":"bt709"})), "");
}
