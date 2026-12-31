use super::{Existing, complete, merge, validate_size};
use crate::novels::{Chapter, source::Batch};

#[test]
fn rolling_feed_keeps_older_chapters_and_rejects_oversized_updates() {
    let mut old = [Existing {
        key: "old".into(),
        bytes: (32 << 20) - 1,
    }];
    let batch = Batch {
        order: vec!["old".into(), "new".into()],
        chapters: vec![Chapter {
            id: "new".into(),
            title: "下一章".into(),
            body: "x".into(),
        }],
        warning: None,
        more: false,
        offset: 0,
        finished: false,
    };
    assert_eq!(merge(&old, &batch), ["old", "new"]);
    let batch = validate_size(&old, batch).unwrap();
    old[0].bytes += 1;
    assert!(validate_size(&old, batch).is_err());
}

#[test]
fn end_marker_waits_for_remaining_batches_and_missing_chapters() {
    let mut batch = Batch {
        order: vec![],
        chapters: vec![],
        warning: None,
        more: true,
        offset: 0,
        finished: true,
    };
    assert!(!complete(&batch));
    batch.more = false;
    assert!(complete(&batch));
    batch.warning = Some("缺章");
    assert!(!complete(&batch));
    batch.warning = None;
    batch.finished = false;
    assert!(!complete(&batch));
}
