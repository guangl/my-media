use super::{count, park};
use serde_json::json;

#[test]
fn parks_only_retired_records_and_never_overwrites_a_backup() {
    let mut state = json!({
        "shows":{"a":{"kind":"av"},"b":{"kind":"movie","ref":"tmdb:1"}},
        "people":{"p":{"kind":"av"},"q":{"kind":"movie"}},
        "jobs":{"old":{"key":"a"},"orphan":{"kind":"av"},"other":{"key":"b"}},
        "history":{"a":{},"b":{}},
        "_upgrades":{"j":{"ref":"av:ABC","tag":"t"},"k":{"title":"私密视频"},"film":{"title":"Demo"}},
        "_quality":{"cleanup":{"old":{},"t":{},"z":{"kind":"av"},"other":{}}}
    });
    park(&mut state).unwrap();
    assert_eq!(count(&state), 2);
    assert_eq!(state["jobs"], json!({"other":{"key":"b"}}));
    assert_eq!(state["history"], json!({"b":{}}));
    assert_eq!(state["_quality"]["cleanup"], json!({"other":{}}));
    assert_eq!(state["_upgrades"], json!({"film":{"title":"Demo"}}));
    let snapshot = state.clone();
    park(&mut state).unwrap();
    assert_eq!(state, snapshot);
    for (field, key) in [
        ("people", "p"),
        ("history", "a"),
        ("jobs", "old"),
        ("_upgrades", "j"),
        ("cleanup", "t"),
    ] {
        let mut conflict = snapshot.clone();
        let record = snapshot["_pendingMigration"][field][key].clone();
        if field == "cleanup" {
            conflict["_quality"][field][key] = record;
        } else {
            conflict[field][key] = record;
        }
        assert!(park(&mut conflict).is_err(), "{field}");
    }
    state["shows"]["a"] = json!({"kind":"av"});
    assert!(park(&mut state).is_err());
    assert!(park(&mut json!({"_pendingMigration":1})).is_err());
    assert!(
        park(&mut json!({"_pendingMigration":{"shows":0},"shows":{"a":{"kind":"av"}}})).is_err()
    );
    let mut fresh = json!({});
    park(&mut fresh).unwrap();
    assert_eq!(fresh, json!({}));
}
