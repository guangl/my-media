use super::{count, park, restore, validate};
use crate::{Acquisition, delivery, id};
use serde_json::json;
use std::fs;
use tempfile::TempDir;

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

#[test]
fn restores_only_verified_private_deliveries_once_without_disclosing_identifiers() {
    let dir = TempDir::new().unwrap();
    let media = dir.path().canonicalize().unwrap().join("ZZZ-005.mkv");
    fs::write(&media, "content").unwrap();
    let stamp = delivery::identity(&media).unwrap();
    let key = id();
    let tag = format!("af-{}", id());
    let secret = "ZZZ-005";
    let legacy = json!({"title":secret,"ref":"av:ZZZ-005","kind":"av","enabled":false,
        "season":1,"total":1,"skip":[],"year":0,"updated":5});
    let receipt = json!({"device":stamp[0],"identity":[stamp[1],stamp[2],stamp[3]],"path":media,"url":secret});
    let mut state = json!({"live":false,"shows":{&key:legacy},"history":{&key:{"1":receipt}},
        "jobs":{&tag:{"tag":tag,"key":key,"kind":"av","state":"完成","n":1,"path":media,"title":secret,"url":secret}},
        "status":{&key:{"finished":true,"available":true,"decisions":[secret]}}});
    park(&mut state).unwrap();
    for (field, name, value) in [
        ("shows", &key, json!({"kind":"movie"})),
        ("jobs", &tag, json!({"key":"other"})),
    ] {
        let mut copy = state.clone();
        copy[field][name] = value;
        let before = copy.clone();
        assert!(!restore(&mut copy));
        assert_eq!(copy, before);
    }
    for (field, name, value) in [
        ("jobs", &tag, json!({"state":"下载中"})),
        ("jobs", &tag, json!({"url":"different"})),
        ("shows", &key, json!({"enabled":true})),
        ("status", &key, json!({"finished":false})),
    ] {
        let mut copy = state.clone();
        crate::merge(&mut copy["_pendingMigration"][field][name], value);
        assert!(!restore(&mut copy));
    }
    let mut partial = state.clone();
    partial["_pendingMigration"]["shows"]["unresolved"] = legacy.clone();
    assert!(restore(&mut partial));
    assert_eq!(count(&partial), 1);
    assert!(!restore(&mut partial));
    let path = dir.path().join("state.json");
    fs::write(&path, state.to_string()).unwrap();
    assert!(Acquisition::for_cutover("relative.json".into()).is_err());
    let offline = Acquisition::for_cutover(path.clone()).unwrap();
    assert_eq!(
        offline.read()["_pendingMigration"],
        state["_pendingMigration"]
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), state.to_string());
    drop(offline);
    for _ in 0..2 {
        let (host, _) = Acquisition::hosted(path.clone(), |_| Ok(false)).unwrap();
        let saved = host.read();
        assert!(saved.get("_pendingMigration").is_none());
        assert_eq!(saved["history"][&key]["1"], receipt);
        assert_eq!(saved["jobs"][&tag]["_legacyShow"], legacy);
        assert_eq!(saved["jobs"][&tag]["_legacyStatus"]["decisions"][0], secret);
        let mut forged = saved["shows"][&key].clone();
        forged["enabled"] = json!(true);
        assert!(validate(&key, &forged).is_err());
        for compact in [false, true] {
            let view = host.snapshot(&json!({"compact":compact,"_readiness":true}));
            assert!(!view.to_string().contains(secret));
            assert_eq!(view["items"][0]["status"], "已完成");
            assert_eq!(view["jobs"][&tag]["state"], "完成");
            assert_eq!(view["_deliveries"][&tag], stamp);
        }
        assert!(
            host.command("toggle", &json!({"keys":[key],"enabled":true}))
                .is_err()
        );
        host.command("toggle", &json!({"keys":[key],"enabled":false}))
            .unwrap();
        assert_eq!(host.read()["status"][&key]["finished"], true);
    }
    let (host, _) = Acquisition::hosted(path, |_| Ok(false)).unwrap();
    host.command("delete", &json!({"key":key})).unwrap();
    assert_eq!(host.read()["jobs"], json!({}));
    assert_eq!(host.read()["history"], json!({}));
    assert!(media.is_file());
    fs::write(&media, "replaced file").unwrap();
    assert!(!restore(&mut state));
    fs::remove_file(media).unwrap();
    assert!(!restore(&mut state));
}
