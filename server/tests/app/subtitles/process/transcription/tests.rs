use super::{Segment, checkpoint, whisper_percent};
use crate::subtitles::Task;
use serde_json::json;
use std::{fs, os::unix::fs::symlink};
use subtitle_core::Cue;
use tempfile::tempdir;

#[test]
fn transcribe_only_reports_whisper_progress() {
    assert_eq!(
        whisper_percent(b"whisper_print_progress_callback: progress =   5%\n"),
        Some(5)
    );
    assert_eq!(whisper_percent(b"whisper: progress = 100%\r\n"), Some(100));
    for line in [
        "full: progress = 101%",
        "model: 6%",
        "progress = 23%",
        "log: progress = 2% extra",
    ] {
        assert_eq!(whisper_percent(line.as_bytes()), None);
    }
}

#[test]
fn segments_share_context_and_report_whole_track_progress() {
    let a = Segment::new(0, 620_000);
    let b = Segment::new(300_000, 620_000);
    let c = Segment::new(600_000, 620_000);
    assert_eq!((a.offset(), a.length()), (0, 305_000));
    assert_eq!((b.offset(), b.length()), (295_000, 310_000));
    assert_eq!((c.offset(), c.length()), (595_000, 25_000));
    assert_eq!(a.percent(100), b.percent(0));
    assert_eq!(b.percent(100), c.percent(0));
    assert_eq!(c.percent(100), 100);
    assert!(c.parse(b"").unwrap().is_empty());
    assert!(c.parse(b"1\n00:00:24,000 --> 00:00:28,000\nOut\n").is_err());
    let line = |start, end, text: &str| Cue {
        start,
        end,
        text: text.into(),
    };
    let mut out = Vec::new();
    a.append(
        &mut out,
        vec![
            line(298_900, 300_900, "Same"),
            line(302_000, 304_000, "Next"),
        ],
    );
    b.append(
        &mut out,
        vec![line(4_100, 6_100, "Same"), line(7_000, 9_000, "Next")],
    );
    assert_eq!(out.len(), 2);
    assert_eq!((out[0].start, out[0].end), (298_900, 301_100));
    assert_eq!(out[1].start, 302_000);
}

#[test]
fn identity_survives_new_lease_but_not_media_model_or_language_changes() {
    let mut task: Task = serde_json::from_value(json!({
        "item_id":"id","file_id":"file","version":"original","language":"zh-CN",
        "path":"movie","root":"media","lease":"one","auto_fill":true,"review":false,"duration":620.
    }))
    .unwrap();
    let key = |task: &Task| checkpoint::key(task, "model", "version");
    let saved = key(&task);
    task.lease = "two".into();
    assert_eq!(key(&task), saved);
    assert_ne!(checkpoint::key(&task, "model", "updated"), saved);
    task.version = "new".into();
    assert_ne!(key(&task), saved);
    task.version = "original".into();
    task.language = "ja".into();
    assert_ne!(key(&task), saved);
}

#[tokio::test]
async fn only_reuses_intact_segments_in_their_original_slot() {
    let data = tempdir().unwrap();
    let dir = checkpoint::open(data.path(), &"a".repeat(64))
        .await
        .unwrap();
    let first = dir.join("0.part");
    let second = dir.join("300000.part");
    checkpoint::save(first.clone(), b"record".to_vec())
        .await
        .unwrap();
    assert_eq!(checkpoint::read(&first).await.unwrap(), b"record");
    fs::copy(&first, &second).unwrap();
    assert!(checkpoint::read(&second).await.is_none());
    let mut corrupt = fs::read(&first).unwrap();
    corrupt.pop();
    fs::write(&first, corrupt).unwrap();
    assert!(checkpoint::read(&first).await.is_none());
    checkpoint::save(first.clone(), vec![]).await.unwrap();
    assert!(checkpoint::read(&first).await.unwrap().is_empty());
    let link = data.path().join("transcription").join("b".repeat(64));
    symlink(data.path(), link).unwrap();
    assert!(
        checkpoint::open(data.path(), &"b".repeat(64))
            .await
            .is_err()
    );
}
