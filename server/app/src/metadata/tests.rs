use super::kind;
use super::source::{listed_link, matches_broadcast};

use serde_json::json;

#[test]
fn explicit_media_type_overrides_documentary_inference() {
    assert_eq!(kind("documentary", "", ""), "movie");
    assert_eq!(kind("documentary", "1", ""), "tv");
    assert_eq!(kind("documentary", "1", "movie"), "movie");
}

#[test]
fn broadcast_offset_needs_independent_number_and_matching_ids() {
    let mut ep = json!({"subject_id":7,"id":31,"type":0,"sort":3,"airdate":"2026-10-9\u{200b}"});
    let air = "2026-10-01".parse().unwrap();
    assert!(matches_broadcast(&ep, 7, 31, air, Some(3)));
    assert!(!matches_broadcast(&ep, 7, 31, air, None));
    assert!(!matches_broadcast(&ep, 7, 31, air, Some(4)));
    assert!(!matches_broadcast(&ep, 8, 31, air, Some(3)));
    assert!(!matches_broadcast(&ep, 7, 32, air, Some(3)));
    ep["type"] = json!(1);
    assert!(!matches_broadcast(&ep, 7, 31, air, Some(3)));
    ep["type"] = json!(0);
    ep["airdate"] = json!("2026-10-10");
    assert!(!matches_broadcast(&ep, 7, 31, air, Some(3)));
    ep["airdate"] = json!("2026-10-01\u{200b}");
    assert!(matches_broadcast(&ep, 7, 31, air, None));
}

#[test]
fn batch_requires_one_complete_episode_from_the_expected_subject() {
    let row = json!({"id":22,"subject_id":11,"type":0,"name":"第13話","name_cn":"","desc":""});
    let page = json!({"data":[row]});
    assert_eq!(listed_link(&page, 11, 22), Some(&row));
    assert!(listed_link(&page, 12, 22).is_none());
    assert!(listed_link(&page, 11, 23).is_none());
    assert!(listed_link(&json!({"data":[row,row]}), 11, 22).is_none());
    assert!(
        listed_link(
            &json!({"data":[{"id":22,"subject_id":11,"type":0}]}),
            11,
            22
        )
        .is_none()
    );
}
