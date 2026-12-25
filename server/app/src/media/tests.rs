use super::sidecars::{available, discover};
use super::{file_version, same};
use std::fs;
use tempfile::tempdir;

#[tokio::test]
async fn subtitle_discovery_separates_bitmap_tracks_and_longer_video_names() {
    let dir = tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    for name in [
        "a.mkv",
        "a.extended.mkv",
        "a.extended.en.srt",
        "a.zh.srt",
        "a.en.idx",
        "a.en.sub",
        "a.fr.idx",
        "a.sup",
    ] {
        fs::write(path(name), b"data").unwrap();
    }
    let video = path("a.mkv");
    let video = video.to_str().unwrap();
    assert_eq!(discover(video, "").await, vec![path("a.zh.srt")]);
    assert_eq!(
        available(video, "", true).await,
        vec![path("a.en.idx"), path("a.sup"), path("a.zh.srt")]
    );
}

#[test]
fn changing_a_cue_invalidates_the_shared_audio_fingerprint() {
    let dir = tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("record.flac");
    fs::write(&path, b"audio").unwrap();
    let fingerprint = || format!("{}:music", file_version(&path, &path.metadata().unwrap()));
    let original = fingerprint();
    assert!(same(path.to_str().unwrap(), &original));
    fs::write(path.with_extension("cue"), b"new track boundaries").unwrap();
    assert!(!same(path.to_str().unwrap(), &original));
    assert!(same(path.to_str().unwrap(), &fingerprint()));
}
