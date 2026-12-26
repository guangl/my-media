use super::{Checked, Episode, report};
use serde_json::json;
use std::collections::BTreeMap;

#[test]
fn catalog_projection_only_keeps_reconciled_missing_episodes_in_numeric_order() {
    let mut checked = BTreeMap::new();
    for (series, season, episode, state) in [
        ("B", 2, 100, "missing"),
        ("B", 1, 7, "missing"),
        ("B", 1, 3, "missing"),
        ("A", 3, 1, "missing"),
        ("C", 1, 2, "present"),
        ("C", 1, 3, "unknown"),
        ("C", 1, 4, "ignored"),
        ("C", 1, 5, "upcoming"),
    ] {
        checked.insert(
            ((series.into(), "2026".into()), season, episode),
            Checked {
                ep: Episode::default(),
                action: None,
                muted: false,
                ignored: false,
                uncertain: false,
                state,
            },
        );
    }
    assert_eq!(
        report::missing(checked, false),
        json!({"include":false,"works":[
            {"series":"B","year":"2026","episodes":"S01E03、S01E07、S02E100"},
            {"series":"A","year":"2026","episodes":"S03E01"}
        ]})
    );
    assert_eq!(
        report::missing(BTreeMap::new(), true),
        json!({"include":true,"works":[]})
    );
}
