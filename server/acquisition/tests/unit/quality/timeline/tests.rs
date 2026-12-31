use super::{Audio, CAPTIONS, UNMAPPED, clock, parse, retime, stamp};
use super::{compare, intent, recover};
use crate::delivery::{identity, probe};
use media_organizer_core::disk::delivery as disk;
use serde_json::json;
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn signal(seconds: usize) -> Vec<i16> {
    let mut x = 11_u32;
    (0..seconds * 400)
        .map(|_| {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            (x >> 16) as i16
        })
        .collect()
}

#[test]
fn maps_a_scene_and_subtitles_across_independent_edits() {
    let before = signal(900);
    let after = [
        vec![0; 90 * 400],
        before[..400 * 400].to_vec(),
        before[420 * 400..].to_vec(),
    ]
    .concat();
    let map = Audio::new(&before, &after).unwrap();
    assert_eq!(map.locate(750000), Ok(820000));
    assert_eq!(map.locate(410000), Err(UNMAPPED));
    let mut cues=parse("1\n00:00:12,000 --> 00:00:13,000\n开场\n\n2\n00:07:31,000 --> 00:07:32,000\n途中\n\n3\n00:12:30,000 --> 00:12:32,000\n重逢").unwrap();
    retime(&mut cues, &map, 900000).unwrap();
    assert_eq!(cues[0].start, 102000);
    assert_eq!(cues[2].start, 820000);
    assert_eq!(clock(820000), "00:13:40,000");
    assert_eq!(stamp("00:60:01,000"), Err(CAPTIONS));
    assert_eq!(
        parse("1\n00:00:01,000 --> 00:00:00,000\n错版"),
        Err(CAPTIONS)
    );
}

#[test]
fn missing_repeated_and_silent_windows_fail_closed() {
    let before = signal(900);
    let deleted = [&before[..740 * 400], &before[760 * 400..]].concat();
    let repeated = [&before[..], &before[740 * 400..760 * 400]].concat();
    for after in [&deleted, &repeated] {
        assert_eq!(
            Audio::new(&before, after).unwrap().locate(750000),
            Err(UNMAPPED)
        );
    }
    let quiet = vec![0; 8000];
    assert_eq!(
        Audio::new(&quiet, &quiet).unwrap().locate(5000),
        Err(UNMAPPED)
    );
}

pub(in crate::quality) fn fixture(root: &Path) {
    let old = root.join("original.mkv");
    let new = root.join("new.mkv");
    let srt = root.join("cue.srt");
    fs::write(&srt,"1\n00:00:12,000 --> 00:00:13,000\n开场\n\n2\n00:07:31,000 --> 00:07:32,000\n途中\n\n3\n00:12:30,000 --> 00:12:32,000\n重逢\n").unwrap();
    let before = signal(900);
    let after = [
        signal(90).into_iter().map(|v| !v).collect(),
        before[..400 * 400].to_vec(),
        before[420 * 400..].to_vec(),
    ]
    .concat();
    for (target, pcm, video) in [
        (&old, &before, "color=s=64x64:r=1:d=900"),
        (&new, &after, "testsrc2=s=160x90:r=1:d=970"),
    ] {
        let audio = root.join("audio.pcm");
        fs::write(
            &audio,
            pcm.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>(),
        )
        .unwrap();
        let mut cmd = Command::new("ffmpeg");
        cmd.args([
            "-v", "error", "-f", "lavfi", "-i", video, "-f", "s16le", "-ar", "400", "-ac", "1",
            "-i",
        ])
        .arg(&audio);
        if target == &old {
            cmd.arg("-i")
                .arg(&srt)
                .args(["-metadata:s:s:0", "language=zho", "-c:s", "srt"]);
        }
        assert!(
            cmd.args(["-c:v", "mpeg4", "-c:a", "pcm_s16le", "-ar", "8000"])
                .arg(target)
                .status()
                .unwrap()
                .success()
        );
    }
}

#[test]
fn real_mkv_migrates_cues_and_recovers_both_sides_of_publish() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    fixture(&root);
    let old = root.join("original.mkv");
    let new = root.join("new.mkv");
    let backup = root.join(".quality-test.bak");
    let srt = root.join("cue.srt");
    let a = probe(&old).unwrap();
    let b = probe(&new).unwrap();
    let mut item = json!({"itemId":"test","separateCut":false,"resumeCount":1,"resumePosition":750.,"subtitleLanguage":"zh-CN"});
    let mut unwatched = item.clone();
    unwatched["resumeCount"] = json!(0);
    unwatched["resumePosition"] = json!(null);
    assert_eq!(
        compare(&old, &new, &a, &b, &unwatched).unwrap().mapped,
        None
    );
    let wrong = root.join("wrong.mkv");
    assert!(
        Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&new)
            .arg("-i")
            .arg(&srt)
            .args([
                "-map",
                "0",
                "-map",
                "1",
                "-c",
                "copy",
                "-metadata:s:s:0",
                "language=zho"
            ])
            .arg(&wrong)
            .status()
            .unwrap()
            .success()
    );
    assert!(matches!(
        compare(&old, &wrong, &a, &probe(&wrong).unwrap(), &item),
        Err(CAPTIONS)
    ));
    let edit = compare(&old, &new, &a, &b, &item).unwrap();
    assert_eq!(edit.mapped, Some(820.));
    let stage = edit.stage(&old, &new, &a, &b, &json!({})).unwrap();
    let prior = identity(&old).unwrap();
    let journal = intent(&item, &old, "test", &prior, &stage, &edit, false).unwrap();
    let mut state = json!({"history":{},"_quality":{},"_upgrades":{"test":{"tag":"test"}},"_switching":journal});
    let mut aborted = state.clone();
    recover(&mut aborted).unwrap();
    assert!(aborted["_revisions"].is_null());
    disk::UpgradeBackup::prepare(&old, &prior)
        .unwrap()
        .install(stage, &old, &backup)
        .unwrap();
    recover(&mut state).unwrap();
    recover(&mut state).unwrap();
    assert_eq!(state["_revisions"]["test"].as_array().unwrap().len(), 1);
    assert_eq!(state["_revisions"]["test"][0]["mapped"], true);
    item["resumePosition"] = json!(820.);
    let reverse = compare(&old, &backup, &probe(&old).unwrap(), &a, &item).unwrap();
    assert_eq!(reverse.mapped, Some(750.));
    fs::write(old.with_extension("zh.srt"), "手工字幕").unwrap();
    assert!(compare(&old, &backup, &probe(&old).unwrap(), &a, &item).is_err());
}

#[test]
fn restores_only_an_unbroken_chain_of_verified_revisions() {
    let mut state = json!({"history":{},"_revisions":{"item":[
        {"current":[1,2,3,4],"tag":"first"},{"original":[1,2,3,4],"tag":"second"}
    ]}});
    let next = json!([1, 20, 3, 4]);
    super::super::record(
        &mut state,
        "item",
        &json!([1, 30, 3, 4]),
        next.clone(),
        "second",
        None,
    );
    assert_eq!(state["_revisions"]["item"][0]["current"], next);
}

#[test]
fn rejects_unverifiable_cut_inputs_before_staging() {
    let tmp = tempdir().unwrap();
    let file = tmp.path().join("movie.mkv");
    let backup = tmp.path().join("previous.bak");
    let info = json!({"subtitleCount":1,"chinese":true,"subtitleCodecs":["subrip"]});
    let item = json!({"separateCut":false,"resumeCount":0,"subtitleLanguage":"zh-CN"});
    for (field, value) in [
        ("separateCut", json!(true)),
        ("resumeCount", json!(2)),
        ("subtitleLanguage", json!("fr")),
    ] {
        let mut other = item.clone();
        other[field] = value;
        assert!(matches!(
            compare(&file, &backup, &info, &info, &other),
            Err(CAPTIONS)
        ));
    }
    for (field, value) in [
        ("subtitleCount", json!(2)),
        ("chinese", json!(false)),
        ("subtitleCodecs", json!(["ass"])),
        ("attachmentCount", json!(1)),
    ] {
        let mut other = info.clone();
        other[field] = value;
        assert!(matches!(
            compare(&file, &backup, &other, &info, &item),
            Err(CAPTIONS)
        ));
    }
    assert!(matches!(
        compare(&file.with_extension("mp4"), &backup, &info, &info, &item),
        Err(CAPTIONS)
    ));
    assert!(matches!(
        compare(&file, &backup.with_extension("avi"), &info, &info, &item),
        Err(CAPTIONS)
    ));
    let subs = tmp.path().join("Subs");
    fs::create_dir(&subs).unwrap();
    fs::write(subs.join("other.srt"), "unrelated").unwrap();
    super::clear_sidecars(&file).unwrap();
    fs::write(subs.join("Movie.zh.srt"), "手工修改").unwrap();
    assert_eq!(super::clear_sidecars(&file), Err(CAPTIONS));
    assert!(Audio::new(&[], &[]).is_err());
    let pcm = signal(20);
    let audio = Audio::new(&pcm, &pcm).unwrap();
    assert_eq!(audio.locate(20000), Err(UNMAPPED));
    for bad in [
        "",
        "1\n00:00:01,000 --> 00:00:02,000\n空",
        "1\n00:00:01,000 --> 00:00:02,000\n",
    ] {
        assert_eq!(parse(bad), Err(CAPTIONS));
    }
}
