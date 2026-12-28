use super::{Library, next_episode, view, work};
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
