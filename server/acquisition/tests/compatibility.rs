//! Captured from the legacy service using synthetic subscriptions, sequential
//! UUIDs and a fixed clock. Keep the input bytes separate from its API responses
//! so read-only requests also exercise the original on-disk format.
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use support::Service;
use tempfile::TempDir;

mod support;

const STATE: &[u8] = include_bytes!("fixtures/legacy-state.json");
const CONTRACT: &[u8] = include_bytes!("fixtures/legacy-contract.json");
const EXTENDED: &[u8] = include_bytes!("fixtures/legacy-people-quality.json");
const EXTENDED_CONTRACT: &[u8] = include_bytes!("fixtures/legacy-people-quality-contract.json");

#[test]
fn preview_accepts_legacy_inventory_on_stdin() {
    let dir = TempDir::new().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mymedia-subscriptions"))
        .arg("preview")
        .env_clear()
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let input = json!([[{"title":"Show","season":1,"url":"https://example.org/rss","enable":false}],{"Show/1":["Show S01E02.mkv"]}]);
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
    let state: Value =
        serde_json::from_slice(&fs::read(dir.path().join("demo/acceptance.json")).unwrap())
            .unwrap();
    assert_eq!(state["inventory"], input[1]);
    assert_eq!(state["shows"].as_object().unwrap().len(), 1);
    assert_eq!(state["live"], false);
    assert_eq!(state["jobs"], json!({}));
}

fn preview(path: &Path, private: bool) -> Service {
    Service::start(&BTreeMap::from([
        ("STATE".into(), path.to_str().unwrap().into()),
        ("TOKEN".into(), "test-only-compatibility".into()),
        ("PREVIEW".into(), "1".into()),
        ("AV_PREVIEW".into(), if private { "1" } else { "0" }.into()),
    ]))
}

fn compare_views(service: &Service, expected: &Value, path: &Path, original: &[u8]) {
    for (view, body) in [
        ("full", json!({})),
        ("compact", json!({"compact":true})),
        ("readiness", json!({"_readiness":true})),
    ] {
        assert_eq!(service.post("state", body), expected[view], "{view}");
        assert_eq!(fs::read(path).unwrap(), original, "{view} rewrote state");
    }
}

fn by_kind(view: &Value) -> Value {
    let mut result = Map::new();
    for show in view["shows"].as_object().unwrap().values() {
        let mut fields = show.as_object().unwrap().clone();
        fields.remove("updated");
        let kind = show["kind"].as_str().unwrap();
        assert!(
            result
                .insert(kind.to_owned(), Value::Object(fields))
                .is_none()
        );
    }
    Value::Object(result)
}

#[test]
fn reads_legacy_snapshots_and_round_trips_active_subscriptions() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("state.json");
    fs::write(&path, STATE).unwrap();
    let mut expected: Value = serde_json::from_slice(CONTRACT).unwrap();
    let original: Value = serde_json::from_slice(STATE).unwrap();
    let legacy = original["shows"]
        .as_object()
        .unwrap()
        .iter()
        .find(|(_, v)| v["kind"] == "av")
        .unwrap()
        .0;
    for view in ["full", "compact", "readiness"] {
        let obj = &mut expected[view];
        obj["pendingMigration"] = json!(1);
        obj["kinds"] = json!(["anime", "movie", "series"]);
        obj["sources"].as_object_mut().unwrap().remove("av");
        obj["shows"].as_object_mut().unwrap().remove(legacy);
        obj["items"]
            .as_array_mut()
            .unwrap()
            .retain(|v| v["kind"] != "av");
    }
    expected["resaved"].as_object_mut().unwrap().remove("av");
    let service = preview(&path, true);
    compare_views(&service, &expected, &path, STATE);
    let keys: Vec<_> = expected["full"]["shows"]
        .as_object()
        .unwrap()
        .keys()
        .collect();
    assert_eq!(
        service.post("toggle", json!({"keys":keys,"enabled":false})),
        expected["toggle"]
    );
    let paused = service.post("state", json!({}));
    for key in &keys {
        assert_eq!(paused["shows"][*key]["enabled"], false);
    }
    assert_eq!(
        service.post("interval", json!({"minutes":6000})),
        expected["interval"]
    );
    for key in keys {
        assert_eq!(
            service.post("delete", json!({"key":key})),
            expected["delete"][key]
        );
    }
    assert_eq!(service.post("state", json!({}))["shows"], json!({}));
    for (index, show) in expected["shows"].as_array().unwrap().iter().enumerate() {
        if show["kind"] == "av" {
            service.expect("save", json!({"show":show}), 400);
            continue;
        }
        assert_eq!(
            service.post("save", json!({"show":show})),
            expected["saved"][index]
        );
    }
    let view = service.post("state", json!({}));
    assert_eq!(by_kind(&view), expected["resaved"]);
    assert_eq!(view["interval"], 1440);
    drop(service);
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        saved["_pendingMigration"]["shows"][legacy],
        original["shows"][legacy]
    );
    let restarted = preview(&path, true);
    assert_eq!(restarted.post("state", json!({})), view);
}

#[test]
fn projects_legacy_credits_and_upgrade_queues_without_exposing_internal_records() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("state.json");
    fs::write(&path, EXTENDED).unwrap();
    let expected: Value = serde_json::from_slice(EXTENDED_CONTRACT).unwrap();
    let service = preview(&path, true);
    let mut active = expected["public"].clone();
    active["pendingMigration"] = json!(2);
    assert_eq!(service.post("state", json!({})), active);
    assert_eq!(
        service.expect("quality", json!({"op":"advance"}), 400),
        json!({"detail":"验收副本禁止调度和下载"})
    );
    drop(service);
    let public = preview(&path, false);
    assert_eq!(public.post("state", json!({})), active);
    let private_key = &expected["full"]["people"][2]["key"];
    assert_eq!(
        public.expect("people", json!({"op":"unfollow","key":private_key}), 400),
        json!({"detail":"人物订阅不存在"})
    );
    assert_eq!(fs::read(&path).unwrap(), EXTENDED);
}

#[test]
fn parks_legacy_records_without_replaying_identifiers_or_touching_downloads() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("state.json");
    let mut state: Value = serde_json::from_slice(EXTENDED).unwrap();
    let key = state["shows"]
        .as_object()
        .unwrap()
        .iter()
        .find(|(_, v)| v["kind"] == "av")
        .unwrap()
        .0
        .clone();
    let rule = state["people"]
        .as_object()
        .unwrap()
        .iter()
        .find(|(_, v)| v["kind"] == "av")
        .unwrap()
        .0
        .clone();
    state["jobs"]["af-old"] = json!({"key":key,"state":"下载中","tag":"af-old"});
    state["history"][&key] = json!({"1":{"path":"original"}});
    let original = serde_json::to_vec(&state).unwrap();
    fs::write(&path, &original).unwrap();
    let env = BTreeMap::from([
        ("STATE".into(), path.to_str().unwrap().into()),
        ("TOKEN".into(), "test-only-compatibility".into()),
        ("AV_LIBRARY".into(), "/unused".into()),
        ("AV_SOURCE".into(), "multi".into()),
    ]);
    let app = Service::start(&env);
    for body in [
        json!({}),
        json!({"compact":true}),
        json!({"_credits":true,"_readiness":true}),
    ] {
        let view = app.post("state", body);
        assert_eq!(view["kinds"], json!(["anime", "movie", "series"]));
        assert_eq!(view["pendingMigration"], 2);
        for field in ["_pendingMigration", "avSource"] {
            assert!(view.get(field).is_none());
        }
        for marker in ["ZZZ-005", "fixture-person", "af-old"] {
            assert!(!view.to_string().contains(marker));
        }
    }
    for (action, body) in [
        ("refresh", json!({"key":key})),
        ("toggle", json!({"keys":[key],"enabled":true})),
        ("delete", json!({"key":key})),
        ("people", json!({"op":"refresh","key":rule})),
        (
            "people",
            json!({"op":"search","kind":"av","role":"actress","q":"test"}),
        ),
        ("interval", json!({"avSource":"multi"})),
        ("discover", json!({"kind":"av","q":"ZZZ005"})),
        (
            "quality",
            json!({"op":"status","_movie":{"kind":"movie","ref":"av:ZZZ-005"}}),
        ),
        ("deleteTask", json!({"tag":"af-old"})),
        ("import", json!({"rows":[state["shows"][&key]]})),
    ] {
        app.expect(action, body, 400);
    }
    assert_eq!(fs::read(&path).unwrap(), original);
    app.post("interval", json!({"minutes":20}));
    drop(app);
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for (field, k) in [
        ("shows", &key[..]),
        ("people", &rule[..]),
        ("history", &key[..]),
        ("jobs", "af-old"),
    ] {
        assert_eq!(saved["_pendingMigration"][field][k], state[field][k]);
        assert!(saved[field].get(k).is_none());
    }
    let resumed = Service::start(&env);
    assert_eq!(resumed.post("state", json!({}))["pendingMigration"], 2);
}

#[test]
fn legacy_quality_plan_respects_pause_and_persists_busy_retries_across_restarts() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("state.json");
    fs::write(&path, EXTENDED).unwrap();
    let env = BTreeMap::from([
        ("STATE".into(), path.to_str().unwrap().into()),
        ("TOKEN".into(), "test-only-compatibility".into()),
        (
            "LIBRARY".into(),
            dir.path().join("unmounted").to_str().unwrap().into(),
        ),
    ]);
    let plan = json!({"op":"plan","month":"2026-05"});
    let service = Service::start(&env);
    assert_eq!(service.post("quality", plan.clone()), json!({}));
    assert_eq!(
        service.expect("quality", json!({"op":"defer","itemId":"movie-a"}), 400),
        json!({"detail":"调度已暂停"})
    );
    assert_eq!(fs::read(&path).unwrap(), EXTENDED);
    drop(service);

    // Replay the live variant without connecting an actual downloader. The
    // deliberately missing mount prevents the background worker from acting.
    let mut original: Value = serde_json::from_slice(EXTENDED).unwrap();
    original["live"] = json!(true);
    fs::write(&path, serde_json::to_vec(&original).unwrap()).unwrap();
    let service = Service::start(&env);
    assert_eq!(
        service.post("quality", plan.clone()),
        json!({"itemId":"movie-a"})
    );
    service.post(
        "quality",
        json!({"op":"defer","itemId":"movie-a","busy":true}),
    );
    assert_eq!(
        service.post("quality", plan.clone()),
        json!({"itemId":"movie-b"})
    );
    drop(service);
    let resumed = Service::start(&env);
    assert_eq!(resumed.post("quality", plan), json!({"itemId":"movie-b"}));
    let saved: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    for (k, v) in original["people"].as_object().unwrap() {
        let scope = if v["kind"] == "av" {
            &saved["_pendingMigration"]
        } else {
            &saved
        };
        assert_eq!(scope["people"][k], *v);
    }
    for field in ["_upgrades", "_revisions"] {
        assert_eq!(saved[field], original[field], "{field}");
    }
    assert_eq!(
        saved["_quality"]["remaining"],
        original["_quality"]["remaining"]
    );
    assert!(saved["_quality"]["retry"]["movie-a"].is_number());
}
