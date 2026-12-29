use super::{decode, export};
use crate::infrastructure::rpc::mymedia::subtitles::v1::{LookupResponse, Track};
use std::{fs, path::Path};

#[test]
fn rejects_oversized_malformed_or_untrusted_remote_candidates() {
    let track = Track {
        label: "zh".into(),
        matched: true,
        source: "test".into(),
        srt: "1\n00:00:00,000 --> 00:00:01,000\n你好".into(),
        ..Default::default()
    };
    let response = |candidates| LookupResponse {
        candidates,
        ..Default::default()
    };
    assert!(
        decode(LookupResponse {
            translated: true,
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        decode(LookupResponse {
            written: "unexpected.srt".into(),
            ..Default::default()
        })
        .is_err()
    );
    let good = decode(response(vec![track.clone()])).unwrap();
    assert_eq!(good[0].cues[0].text, "你好");
    assert!(decode(response(vec![track.clone(); 4])).is_err());
    for bad in [
        Track {
            label: String::new(),
            ..track.clone()
        },
        Track {
            label: "x".repeat(65),
            ..track.clone()
        },
        Track {
            label: "a\nb".into(),
            ..track.clone()
        },
        Track {
            source: "x".repeat(121),
            ..track.clone()
        },
        Track {
            source: "abc\n".into(),
            ..track.clone()
        },
        Track {
            srt: "?".into(),
            ..track.clone()
        },
        Track {
            srt: "x".repeat(4 * 1024 * 1024 + 1),
            ..track
        },
    ] {
        assert!(decode(response(vec![bad])).is_err());
    }
}

#[test]
fn only_the_host_publishes_a_scoped_copy_without_overwriting() {
    let dir = tempfile::tempdir().unwrap();
    assert!(export(Path::new("relative"), "key", "test").is_err());
    export(dir.path(), "../unsafe", "original").unwrap();
    assert!(export(dir.path(), "../unsafe", "replace").is_err());
    let files: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
    assert_eq!(files.len(), 1);
    assert_eq!(
        fs::read_to_string(files[0].as_ref().unwrap().path()).unwrap(),
        "original"
    );
}
