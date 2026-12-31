use super::{Cursor, Progress};
use serde_json::{from_value, json, to_value};

fn cursor(kind: &str) -> Cursor {
    Cursor {
        kind: kind.into(),
        indexed: true,
        duration: Some(10.),
        start_ms: Some(2000),
        next_ms: Some(5000),
        progress: Progress::default(),
    }
}

#[test]
fn accepts_only_the_current_cue_interval_and_allows_a_lead_in() {
    let mut row = cursor("music");
    assert!(row.accepts(Progress::default()));
    let mut value = Progress {
        index: 1,
        ..Progress::default()
    };
    for (time, expected) in [(1999, false), (2000, true), (4999, true), (5000, false)] {
        value.position_ms = time;
        assert_eq!(row.accepts(value), expected);
    }
    row.next_ms = None;
    value.position_ms = 10000;
    assert!(row.accepts(value));
    value.position_ms += 1;
    assert!(!row.accepts(value));
    value.position_ms = 4000;
    value.fraction = 0.5;
    assert!(!row.accepts(value));
    row.duration = None;
    value.fraction = 0.;
    assert!(!row.accepts(value));
}

#[test]
fn rejects_wrong_units_and_resets_stale_positions_without_losing_the_version() {
    let mut row = cursor("novel");
    for (fraction, expected) in [
        (-0.1, false),
        (0., true),
        (1., true),
        (1.1, false),
        (f64::NAN, false),
    ] {
        assert_eq!(
            row.accepts(Progress {
                fraction,
                ..Progress::default()
            }),
            expected
        );
    }
    row.progress = Progress {
        version: 7,
        index: 18,
        position_ms: 0,
        fraction: 0.8,
    };
    assert_eq!(row.current(), row.progress);
    row.kind = "comic".into();
    assert!(!row.accepts(row.progress));
    row.progress.fraction = 0.;
    assert!(row.accepts(row.progress));
    row.indexed = false;
    assert_eq!(
        row.current(),
        Progress {
            version: 7,
            ..Progress::default()
        }
    );
}

#[test]
fn requires_exactly_four_numeric_fields() {
    let input = json!({"version": 1, "index": 0, "positionMs": 123, "fraction": 0.0});
    assert_eq!(
        to_value(from_value::<Progress>(input.clone()).unwrap()).unwrap(),
        input
    );
    for key in ["version", "index", "positionMs", "fraction", "path"] {
        let mut invalid = input.clone();
        invalid[key] = json!("0");
        assert!(from_value::<Progress>(invalid).is_err());
    }
    assert!(from_value::<Progress>(json!({})).is_err());
}
