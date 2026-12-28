use super::{Library, apply_details, next_episode, view, work};
use serde_json::json;

#[test]
fn private_details_require_a_private_library_and_exact_id() {
    let mut libs = [Library {
        id: "lib".into(),
        provider: "auto".into(),
        kind: "movie".into(),
        language: "zh-CN".into(),
        root: "/library".into(),
    }];
    let mut s = json!({"kind":"av","ref":"av:ZZZ-001"});
    assert!(work(&s, &libs).is_none());
    libs[0].root = "/media/.private-video".into();
    assert_eq!(work(&s, &libs).unwrap().id, "ZZZ-001");
    for invalid in [
        "av:../ZZZ-001",
        "av:ZZZ-001.mp4",
        "av:ZZZ-001 ZZZ-002",
        "tmdb:123",
    ] {
        s["ref"] = json!(invalid);
        assert!(work(&s, &libs).is_none());
    }
}
#[test]
fn never_send_raw_provider_urls_or_internal_fields() {
    assert_eq!(
        view(
            &json!({"title":"demo","poster":"https://example.invalid/cover","_machine":{"title":"demo"},"path":"secret"})
        ),
        json!({"title":"demo"})
    );
}

#[test]
fn subtitles_follow_active_transfer_then_gaps_then_next_episode() {
    let mut state = json!({
        "shows":{"work":{"kind":"anime"}},
        "status":{"work":{"have":[1,3],"gaps":[2]}},
        "jobs":{"a":{"key":"other","n":9},"b":{"key":"work","state":"downloading","n":5}}
    });
    assert_eq!(next_episode(&state, "work"), 5);
    state["jobs"]["b"]["state"] = json!("完成");
    assert_eq!(next_episode(&state, "work"), 2);
    state["status"]["work"]["gaps"] = json!([]);
    assert_eq!(next_episode(&state, "work"), 4);
}

#[test]
fn search_retains_identity_and_only_adds_compatible_public_details() {
    let fields = json!({"date":"2026-01-22","summary":"剧情","_credits":[1],"_movieLinks":{"tmdb":"123"},
        "poster":format!("/images/posters/{}-1440-q90-v1.webp","a".repeat(64)),
        "_preview":"https://image.tmdb.org/t/p/w342/test.jpg"});
    let mut row = json!({"year":2013,"ref":"wikidata:Q1","image":""});
    apply_details(&mut row, &fields);
    assert!(row.get("details").is_none());
    row["year"] = json!(2026);
    apply_details(&mut row, &fields);
    assert_eq!(row["ref"], "wikidata:Q1");
    assert_eq!(row["image"], fields["_preview"]);
    assert_eq!(row["details"], view(&fields));
    assert!(row["details"].get("_credits").is_none());
    assert!(row["details"].get("_movieLinks").is_none());
}

#[test]
fn private_credit_classification_keeps_unverified_cast_unknown() {
    let solo = view(&json!({"performerCount":1, "date":"2099/01/26"}));
    assert_eq!(solo["solo"], true);
    assert_eq!(solo["date"], "2099-01-26");
    assert_eq!(solo["upcoming"], true);
    assert_eq!(view(&json!({"performerCount":14}))["solo"], false);
    assert_eq!(
        view(&json!({"performerCount":1,"tags":"総集編"}))["solo"],
        false
    );
    let partial = view(&json!({"actors":"甲","date":"2026-02-30"}));
    assert!(partial.get("solo").is_none() && partial.get("upcoming").is_none());
}
