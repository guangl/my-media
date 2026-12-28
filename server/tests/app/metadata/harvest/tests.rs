use super::{CAST_FIELDS, preview};
use serde_json::json;

#[test]
fn maps_movie_series_to_the_library_field() {
    assert_eq!(
        metadata_providers::harvest::patch(
            &json!({"fields":{"series":"First Impression"}}),
            "",
            "",
            &CAST_FIELDS
        )["movieSeries"],
        "First Impression"
    );
}

#[test]
fn never_expands_invalid_harvest_selections() {
    let row = json!({"id":"aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa","revision":"1"});
    assert_eq!(preview::selection(&json!({})).unwrap(), None);
    assert_eq!(
        preview::selection(&json!({"targets":[row]})).unwrap(),
        Some(1)
    );
    for targets in [
        json!([]),
        json!(null),
        json!([row, row]),
        json!([{"id":"wrong","revision":"1"}]),
    ] {
        assert!(preview::selection(&json!({"targets":targets})).is_err());
    }
}
