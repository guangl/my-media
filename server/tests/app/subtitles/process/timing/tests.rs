use super::Inspector;
use crate::{media::version, subtitles::Task};
use serde_json::json;
use std::{env, fs, os::unix::fs::PermissionsExt, path::Path, process::Command, thread};
use subtitle_core::{
    Cue,
    timing::{Alignment, review::Chinese},
};
use tempfile::tempdir;

fn line(start: i64) -> Cue {
    Cue {
        start,
        end: start + 1000,
        text: "Hello".into(),
    }
}

fn fixture(root: &Path, name: &str, duration: u32, inputs: &[&str]) -> Task {
    let path = root.join(name);
    let status = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error"])
        .args(inputs)
        .args([
            "-t",
            &duration.to_string(),
            "-c:a",
            "pcm_s16le",
            "-c:v",
            "ffv1",
        ])
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    serde_json::from_value(json!({
        "path": path, "root": root, "duration": duration, "language": "en", "private": false,
        "file_id": "", "auto_fill": true, "review": false, "lease": "",
        "version": format!("{}:0", version(&path.metadata().unwrap()))
    }))
    .unwrap()
}

#[tokio::test]
async fn seeks_three_regions_and_reuses_evidence_across_candidates() {
    // Isolate process-wide root settings while exercising the real Task::valid.
    const CHILD: &str = "MYMEDIA_TEST_TIMING_CHILD";
    let Some(dir) = env::var_os(CHILD) else {
        let tmp = tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let media = root.join("media");
        let data = root.join("data");
        fs::create_dir(&media).unwrap();
        fs::create_dir(&data).unwrap();
        let output = Command::new(env::current_exe().unwrap())
            .args(["--exact", thread::current().name().unwrap()])
            .env(CHILD, &media)
            .env("MYMEDIA_MEDIA_ROOT", media)
            .env("MYMEDIA_DATA_DIR", data)
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success() && log.contains("1 passed"), "{log}");
        return;
    };
    let root = Path::new(&dir);
    // Dialogue is one second later than the SRT, and the stream itself
    // starts 1.2 seconds after the video. Both must survive input seeking.
    let sound = concat!(
        "aevalsrc='0.5*sin(2*PI*330*t)*(between(mod(t,120),25,26)+",
        "between(mod(t,120),37,38)+between(mod(t,120),51,52)+",
        "between(mod(t,120),75,76))':s=8000"
    );
    let mut task = fixture(
        root,
        "dialogue.mkv",
        360,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=s=64x64:r=1",
            "-itsoffset",
            "1.2",
            "-f",
            "lavfi",
            "-i",
            sound,
        ],
    );
    let mut inspector = Inspector::default();
    assert!(
        inspector
            .inspect(&task, &[line(360_000)])
            .await
            .unwrap()
            .is_none()
    );
    assert!(inspector.rejected() && inspector.samples().is_empty());
    let mut cues: Vec<_> = [0, 120, 240]
        .into_iter()
        .flat_map(|base| [24, 36, 50, 74].map(|s| line((base + s) * 1000)))
        .collect();
    // The first version has an extra cut near the end.
    for cue in &mut cues[8..] {
        *cue = line(cue.start + 2000);
    }
    assert!(inspector.inspect(&task, &cues).await.unwrap().is_none());
    assert_eq!(inspector.samples().len(), 3);
    // A replacement with too little timing evidence must not undo a
    // confirmed cut mismatch, even though the new lines are in range.
    assert!(
        inspector
            .inspect(&task, &[line(4000)])
            .await
            .unwrap()
            .is_none()
    );
    let cached = inspector.samples().as_ptr();
    for cue in &mut cues[8..] {
        *cue = line(cue.start - 2000);
    }
    let check = inspector.inspect(&task, &cues).await.unwrap().unwrap();
    assert_eq!(check.offset, 2200);
    assert!(check.detail.contains("校时"));
    assert_eq!(inspector.samples().as_ptr(), cached);
    fs::write(&task.path, b"replacement").unwrap();
    assert!(inspector.inspect(&task, &cues).await.is_err());
    task.version = format!("{}:0", version(&fs::metadata(&task.path).unwrap()));
    assert!(inspector.inspect(&task, &cues).await.is_err());
    // A corrupt stream is different from a confirmed video without audio.
    assert!(Inspector::default().inspect(&task, &cues).await.is_err());

    for (name, seconds, filter, samples) in [
        ("short.wav", 14, "anullsrc=r=8000:cl=mono", 0),
        ("silent.wav", 90, "anullsrc=r=8000:cl=mono", 3),
        ("no-audio.mkv", 90, "color=s=64x64:r=1", 0),
    ] {
        let task = fixture(root, name, seconds, &["-f", "lavfi", "-i", filter]);
        let mut inspector = Inspector::default();
        let cues = [1, 3, 5, 7, 9, 12].map(|s| line(s * 1000));
        let check = inspector.inspect(&task, &cues).await.unwrap().unwrap();
        assert_eq!(check.offset, 0);
        assert!(check.detail.contains("仅核对时间范围"));
        assert!(!inspector.rejected());
        assert_eq!(inspector.samples().len(), samples);
        assert_eq!(!inspector.sampled_version().is_empty(), seconds >= 90);
    }
}

#[tokio::test]
async fn chinese_verification_limits_calls_across_editions_and_fails_closed_on_lost_access() {
    const CHILD: &str = "MYMEDIA_TEST_CHINESE_TIMING_CHILD";
    let Some(folder) = env::var_os(CHILD) else {
        let temp = tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap();
        let media = dir.join("media");
        let data = dir.join("data");
        fs::create_dir(&media).unwrap();
        fs::create_dir(&data).unwrap();
        let program = dir.join("whisper-cli");
        fs::write(
            &program,
            r#"#!/bin/sh
set -eu
test "$5 $6 $7 $8 $9" = "-l auto -ojf -dtw tiny"
test "${12}" = "-of"
count=0
if test -f "$MYMEDIA_DATA_DIR/count"; then read -r count < "$MYMEDIA_DATA_DIR/count"; fi
count=$((count + 1))
echo "$count" > "$MYMEDIA_DATA_DIR/count"
cat "$MYMEDIA_DATA_DIR/$count.json" > "${13}.json"
"#,
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        let path = env::join_paths(
            std::iter::once(dir.clone()).chain(env::split_paths(&env::var_os("PATH").unwrap())),
        )
        .unwrap();
        let result = Command::new(env::current_exe().unwrap())
            .args(["--exact", thread::current().name().unwrap()])
            .env(CHILD, &dir)
            .env("PATH", path)
            .env("MYMEDIA_MEDIA_ROOT", &media)
            .env("MYMEDIA_DATA_DIR", &data)
            .env("MYMEDIA_WHISPER_MODEL", dir.join("model.bin"))
            .env("MYMEDIA_AUTO_IMPORT", "0")
            .env("MYMEDIA_AUTO_CAPTION_REVIEW", "1")
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&result.stdout);
        assert!(result.status.success() && log.contains("1 passed"), "{log}");
        return;
    };
    let dir = Path::new(&folder);
    let root = dir.join("media");
    let data = dir.join("data");
    let marker = root.join(".media-subscriptions-root");
    fs::write(&marker, b"").unwrap();
    let task = fixture(
        &root,
        "voice.wav",
        232,
        &["-f", "lavfi", "-i", "anullsrc=r=16000:cl=mono"],
    );
    let mut cues = Vec::new();
    let starts = [0, 58, 116, 203];
    for (i, start) in starts.into_iter().enumerate() {
        let mut tokens = Vec::new();
        for (j, sentence) in [
            "公园附近新开了一家水果店",
            "书店里的工作人员正在整理书架",
            "沿着这条小路可以走到博物馆",
            "公交车站旁边有一家面包店",
        ]
        .iter()
        .enumerate()
        {
            let point = 3000 + 6000 * j as i64;
            let text = format!("{}区{}", ["甲", "乙", "丙", "丁"][i], sentence);
            let at = start * 1000 + point;
            cues.push(Cue {
                start: at,
                end: at + 2000,
                text: text.clone(),
            });
            tokens.push(json!({"id":42,"text":text,"p":0.94,"t_dtw":point/10}));
        }
        let reply = json!({"result":{"language":"zh"},"transcription":[{"tokens":tokens}]});
        fs::write(data.join(format!("{}.json", i + 1)), reply.to_string()).unwrap();
    }
    let mut verifier = Chinese::default();
    let header = |vocab| {
        [0x67676d6c_u32, vocab, 0, 0, 0, 4, 0, 0, 0, 4]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>()
    };
    fs::write(dir.join("model.bin"), header(51864)).unwrap();
    assert!(verifier.verify(&task, &cues).await.is_none());
    fs::write(dir.join("model.bin"), header(51865)).unwrap();
    assert_eq!(
        verifier.verify(&task, &cues[..12]).await,
        Some(Alignment::Inconclusive)
    );
    let count = data.join("count");
    assert!(!count.exists());
    for _ in 0..2 {
        assert_eq!(
            verifier.verify(&task, &cues).await,
            Some(Alignment::Consistent(0))
        );
    }
    assert_eq!(fs::read_to_string(&count).unwrap(), "4\n");
    for cue in &mut cues[12..] {
        cue.start -= 5000;
        cue.end -= 5000;
    }
    assert_eq!(
        verifier.verify(&task, &cues).await,
        Some(Alignment::Conflict)
    );
    // Four fresh positions remain. The missing mock replies count as attempts.
    for (i, chunk) in cues.chunks_mut(4).enumerate() {
        for (j, cue) in chunk.iter_mut().enumerate() {
            cue.start = [29, 87, 145, 174][i] * 1000 + 3000 + j as i64 * 6000;
            cue.end = cue.start + 2000;
        }
    }
    for _ in 0..2 {
        assert_ne!(
            verifier.verify(&task, &cues).await,
            Some(Alignment::Consistent(0))
        );
    }
    assert_eq!(fs::read_to_string(&count).unwrap(), "6\n");
    fs::remove_file(&marker).unwrap();
    assert!(verifier.verify(&task, &cues).await.is_none());
}
