use super::Playlist;
use std::{fs, os::unix::fs::symlink};
use tempfile::tempdir;

#[test]
fn local_vod_rewrites_only_validated_media_and_tracks_versions() {
    let dir = tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let path = base.join("film.m3u8");
    let part = base.join("片段 1.ts");
    fs::write(&part, b"ts").unwrap();
    fs::write(&path,"\u{feff}#EXTM3U\r\n#EXTINF:1.5,title\n片段 1.ts\n#EXT-X-DISCONTINUITY\n#EXTINF:2,\n片段 1.ts\n#EXT-X-ENDLIST").unwrap();
    let list = Playlist::load(&path).unwrap();
    assert_eq!(list.duration, 3.5);
    assert_eq!(list.bytes, 2);
    assert!(!list.body.contains("片段"));
    assert!(list.body.contains("1.ts") && list.body.contains("DISCONTINUITY"));
    assert_eq!(list.resource("1.ts").unwrap().path, part.to_str().unwrap());
    for resource in ["../1.ts", "2.ts", "0.m4s", "init.mp4", "original"] {
        assert!(list.resource(resource).is_none());
    }
    fs::write(&part, b"replacement").unwrap();
    assert_ne!(list.stamp(), Playlist::load(&path).unwrap().stamp());
}

#[test]
fn rejects_remote_paths_unfinished_playlists_keys_and_cycles() {
    let dir = tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let path = base.join("film.m3u8");
    fs::write(base.join("part.ts"), b"ok").unwrap();
    symlink(base.join("part.ts"), base.join("link.ts")).unwrap();
    for uri in [
        "https://example.invalid/a.ts",
        "file:///a.ts",
        "../a.ts",
        "/a.ts",
        "link.ts",
        "a.txt",
        "missing.ts",
        "%2e%2e/p.ts",
        ".hidden/a.ts",
    ] {
        fs::write(&path, format!("#EXTM3U\n#EXTINF:2,\n{uri}\n#EXT-X-ENDLIST")).unwrap();
        assert!(Playlist::load(&path).is_none(), "{uri}");
    }
    for invalid in [
        "#EXTINF:2,\npart.ts",
        "#EXTINF:NaN,\npart.ts\n#EXT-X-ENDLIST",
        "#EXT-X-STREAM-INF:BANDWIDTH=1000\nfilm.m3u8",
        "#EXT-X-KEY:METHOD=AES-128,URI=\"secret\"\n#EXTINF:2,\npart.ts\n#EXT-X-ENDLIST",
        "#EXT-X-STREAM-INF:BANDWIDTH=10,AUDIO=\"a\"\nfilm.m3u8",
        "#EXT-X-MEDIA:TYPE=AUDIO,URI=\"audio.m3u8\"",
        "#EXT-X-ENDLIST\npart.ts",
        "#EXTINF:3,\n#EXTINF:4,\npart.ts\n#EXT-X-ENDLIST",
    ] {
        fs::write(&path, format!("#EXTM3U\n{invalid}")).unwrap();
        assert!(Playlist::load(&path).is_none(), "{invalid}");
    }
}
