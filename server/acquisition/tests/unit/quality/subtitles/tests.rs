use super::{SYNC, confirm_language, same_timing, stage};
use crate::{playback::tests::tool, support::with_env};
use serde_json::{Value, json};
use std::{fs, path::Path};
use tempfile::tempdir;

#[test]
fn transfer_language_requires_all_three_samples_for_short_clips() {
    let dir = tempdir().unwrap();
    let base = dir.path();
    fs::write(base.join("audio"), [1_u8; 16000]).unwrap();
    tool(
        base,
        "ffmpeg",
        &format!(
            r#"if [ "${{10}}" = candidate ] && [ "$8" = 50 ]; then exit 0; fi
/bin/cat '{}'"#,
            base.join("audio").display()
        ),
    );
    with_env(&[("TEST_MEDIA_PATH", base.to_str().unwrap())], || {
        assert_eq!(
            confirm_language(Path::new("original"), Path::new("candidate"), 104.),
            Err(SYNC)
        );
    });
}

#[test]
fn transfer_timing_rejects_missing_streams_and_falls_back_for_empty_lists() {
    let mut old = json!({"duration":20.0,"streamDurations":[20.,19.9]});
    let new = json!({"duration":20.1,"streamDurations":[20.]});
    assert!(!same_timing(&old, &new));
    old["streamDurations"] = json!([]);
    assert!(same_timing(&old, &new));
    old["duration"] = json!(19.);
    assert!(!same_timing(&old, &new));
}

#[test]
fn transfer_remux_keeps_verified_extension_and_original_subtitles() {
    let dir = tempdir().unwrap();
    let base = &dir.path().canonicalize().unwrap();
    let old = base.join("old.mkv");
    let src = base.join("source.mkv");
    fs::write(&old, b"old").unwrap();
    fs::write(&src, b"new").unwrap();
    let current = json!({"height":720,"width":1280,"duration":1000.,"subtitleCount":1});
    let actual = json!({"_verifiedExtension":true,"duration":1025.,"width":1920,"height":1080,
        "codec":"H264","audioCount":1,"channels":2,"languages":["jpn"],"subtitleCount":0});
    let streams = json!({"format":{"duration":"1025"},"streams":[
        {"codec_type":"video","codec_name":"h264","height":1080,"width":1920},
        {"codec_type":"audio","codec_name":"aac","channels":2,"tags":{"language":"jpn"}},
        {"codec_type":"subtitle","codec_name":"ass"}
    ]});
    tool(base, "ffprobe", &format!("echo '{streams}'"));
    tool(
        base,
        "ffmpeg",
        r#"case " $* " in *" -map 1:s "*) ;; *) exit 1;; esac
for last do :; done
printf remuxed > "$last""#,
    );
    with_env(&[("TEST_MEDIA_PATH", base.to_str().unwrap())], || {
        let staged = stage(&old, &src, &current, &actual, &Value::Null, true).unwrap();
        assert_eq!(fs::read(staged.path()).unwrap(), b"remuxed");
        assert_eq!(fs::read(&old).unwrap(), b"old");
    });
}
