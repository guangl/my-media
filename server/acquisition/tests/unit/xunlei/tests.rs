use super::{ERROR, control, create, prepare, public_hash, receipt, upgrade_magnet};
use crate::support::{reply, with_env, with_http};
use serde_json::{Value, json};
use std::fs;
use tempfile::tempdir;

const HASH: &str = "1234567890123456789012345678901234567890";
const TAG: &str = "af-0123456789abcdef0123456789abcdef";
fn job() -> Value {
    json!({"kind":"series","tag":TAG,"_expected":HASH,"url":format!("magnet:?xt=urn:btih:{HASH}")})
}

#[test]
fn only_public_video_jobs_are_eligible() {
    let mut j = job();
    assert_eq!(public_hash(&j).as_deref(), Some(HASH));
    for (key, value) in [
        ("kind", json!("av")),
        ("private", json!(true)),
        ("privacy", json!("private")),
        ("_file", json!({})),
        ("movieId", json!(1)),
        (
            "url",
            json!(format!("{}&tr=private", j["url"].as_str().unwrap())),
        ),
    ] {
        let mut bad = j.clone();
        bad[key] = value;
        assert_eq!(public_hash(&bad), None);
    }
    j["_pack"] = json!({"digest":HASH});
    j["url"] = json!(format!(
        "https://share.xfsub.org/torrent/2026/01/01/{HASH}.torrent"
    ));
    assert_eq!(public_hash(&j).as_deref(), Some(HASH));
    j["_pack"]["digest"] = json!("wrong");
    assert_eq!(public_hash(&j), None);
}

#[test]
fn durable_submission_and_matching_receipt() {
    let stage = tempdir().unwrap();
    let root = stage.path().canonicalize().unwrap();
    fs::write(root.join(".media-subscriptions-root"), "").unwrap();
    let path = root.join(TAG);
    with_env(
        &[
            ("XUNLEI_STAGE", root.to_str().unwrap()),
            ("XUNLEI_PRIMARY", "1"),
            ("XUNLEI_API_KEY", "test"),
        ],
        || {
            let mut j = job();
            with_http(
                |_| reply(json!({"online":true,"logged_in":false})),
                || assert!(prepare(&j).is_none()),
            );
            let mut count = 0;
            with_http(
                move |req| {
                    assert_eq!(req.headers()["Authorization"], "Bearer test");
                    assert_eq!(req.url().host_str(), Some("xunlei-api"));
                    match (req.method().as_str(), req.url().path()) {
                        ("GET", "/v1/device") => reply(json!({"online":true,"logged_in":true})),
                        ("GET", "/v1/directories") => reply(
                            json!({"directories":[{"id":"data","display_path":"/data","writable":true},{"id":"root","display_path":"/downloads","writable":true},{"id":"tmp","display_path":"/tmp","writable":true}]}),
                        ),
                        ("POST", "/v1/directories") => {
                            let body: Value =
                                serde_json::from_slice(req.body().unwrap().as_bytes().unwrap())
                                    .unwrap();
                            assert_eq!(body["parent_id"], "root");
                            fs::create_dir(&path).unwrap();
                            reply(
                                json!({"operation":{"status":"confirmed","result":{"id":"folder","name":TAG}}}),
                            )
                        }
                        ("POST", "/v1/tasks") => {
                            assert_eq!(req.headers()["Idempotency-Key"], format!("{TAG}-add"));
                            count += 1;
                            match count {
                                1 => Err("timeout"),
                                2 => reply(
                                    json!({"operation":{"status":"accepted","result":{"id":"123"}}}),
                                ),
                                _ => panic!(),
                            }
                        }
                        ("GET", "/v1/tasks/123") => {
                            count += 1;
                            reply(
                                json!({"id":"123","status":if count==3{"running"}else{"complete"},"progress":100,"url":job()["url"],"destination_id":"folder"}),
                            )
                        }
                        ("POST", "/v1/tasks/123/pause") => {
                            reply(json!({"operation":{"status":"accepted"}}))
                        }
                        _ => panic!("unexpected request"),
                    }
                },
                || {
                    j["_xl"] = prepare(&j).unwrap();
                    assert_eq!(create(&mut j), Err(ERROR));
                    assert!(receipt(&mut j).unwrap()["progress"].as_f64().unwrap() < 1.);
                    assert_eq!(receipt(&mut j).unwrap()["progress"], 1.);
                    control(&mut j, "stop").unwrap();
                    j["_xl"]["dest"] = json!("other");
                    assert_eq!(control(&mut j, "stop"), Err(ERROR));
                },
            );
        },
    );
}

fn reserved_job() -> Value {
    let mut j = job();
    j["_xl"] = json!({"dest":"folder","digest":HASH});
    j
}
fn confirmed_job() -> Value {
    let mut j = reserved_job();
    j["_xl"]["id"] = json!("Task_-123");
    j
}
fn matching_task() -> Value {
    json!({"id":"Task_-123","destination_id":"folder","url":job()["url"],"status":"running","progress":25,"speed_bytes_per_second":1200})
}

#[test]
fn public_magnets_and_pack_urls_must_bind_to_the_same_identity() {
    assert_eq!(prepare(&job()), None);
    let mut j = job();
    j["kind"] = json!("movie");
    j["_expected"] = Value::Null;
    assert_eq!(public_hash(&j).as_deref(), Some(HASH));
    for (key, bad) in [
        ("tag", json!("../movie")),
        ("_disc", json!(true)),
        ("_swap", json!({"phase":"offer"})),
        ("url", json!("magnet:?xt=urn:btih:invalid")),
    ] {
        let mut changed = j.clone();
        changed[key] = bad;
        assert_eq!(public_hash(&changed), None, "{key}");
    }
    let mut pack = job();
    pack["_pack"] = json!({"digest":HASH});
    for url in [
        format!("https://untrusted.invalid/torrent/{HASH}.torrent"),
        format!("https://itorrents.net/torrent/{}.torrent", "a".repeat(40)),
        format!("https://itorrents.net/torrent/{HASH}.torrent?token=secret"),
    ] {
        pack["url"] = json!(url);
        assert_eq!(public_hash(&pack), None);
    }
    pack["url"] = json!(format!("https://itorrents.net/torrent/{HASH}.torrent"));
    assert_eq!(public_hash(&pack).as_deref(), Some(HASH));
}

#[test]
fn preparation_requires_one_writable_root_and_an_existing_unsymlinked_folder() {
    let temp = tempdir().unwrap();
    let stage = temp.path().canonicalize().unwrap();
    fs::write(stage.join(".media-subscriptions-root"), "").unwrap();
    with_env(
        &[
            ("XUNLEI_STAGE", stage.to_str().unwrap()),
            ("XUNLEI_PRIMARY", "1"),
            ("XUNLEI_API_KEY", "key"),
        ],
        || {
            for reason in [
                "offline",
                "multiple",
                "system_only",
                "readonly",
                "root_id",
                "wrong_name",
                "no_id",
                "missing",
                "symlink",
            ] {
                if reason == "symlink" {
                    std::os::unix::fs::symlink(&stage, stage.join(TAG)).unwrap();
                }
                with_http(
                    move |req| match (req.method().as_str(), req.url().path()) {
                        ("GET", "/v1/device") => {
                            reply(json!({"logged_in":true,"online":reason!="offline"}))
                        }
                        ("GET", "/v1/directories") => {
                            assert_ne!(reason, "offline");
                            let directory = json!({"display_path":if reason=="system_only"{"/data"}else{"/downloads"},"id":if reason=="root_id"{""}else{"root"},"writable":reason!="readonly"});
                            let list = if reason == "multiple" {
                                json!([directory, directory])
                            } else {
                                json!([directory])
                            };
                            reply(json!({"directories":list}))
                        }
                        ("POST", "/v1/directories") => {
                            assert!(matches!(
                                reason,
                                "wrong_name" | "no_id" | "missing" | "symlink"
                            ));
                            assert_eq!(req.headers()["Idempotency-Key"], format!("{TAG}-dir"));
                            let body: Value =
                                serde_json::from_slice(req.body().unwrap().as_bytes().unwrap())
                                    .unwrap();
                            assert_eq!(body, json!({"parent_id":"root","name":TAG}));
                            reply(
                                json!({"operation":{"status":"confirmed","result":{"id":if reason=="no_id"{""}else{"folder"},"name":if reason=="wrong_name"{"other"}else{TAG}}}}),
                            )
                        }
                        _ => panic!("unexpected task operation"),
                    },
                    || assert_eq!(prepare(&job()), None, "{reason}"),
                );
            }
        },
    )
}

#[test]
fn explicit_rejection_is_the_only_creation_failure_that_allows_fallback() {
    assert_eq!(create(&mut reserved_job()), Err(ERROR));
    with_env(&[("XUNLEI_API_KEY", "test")], || {
        for (key, bad) in [("digest", json!("wrong")), ("dest", json!(""))] {
            let mut j = reserved_job();
            j["_xl"][key] = bad;
            with_http(
                |_| panic!("invalid reservation must stay local"),
                || assert_eq!(create(&mut j), Err(ERROR)),
            );
        }
        for (code, body, expect) in [
            (
                400,
                json!({"operation":{"status":"failed"}}).to_string(),
                Ok(false),
            ),
            (
                503,
                json!({"operation":{"status":"confirmed","result":{"id":"id"}}}).to_string(),
                Err(ERROR),
            ),
            (
                500,
                json!({"operation":{"status":"accepted","result":{"id":"id"}}}).to_string(),
                Err(ERROR),
            ),
            (
                200,
                json!({"operation":{"status":"confirmed","result":{}}}).to_string(),
                Err(ERROR),
            ),
            (
                200,
                json!({"operation":{"status":"pending"}}).to_string(),
                Err(ERROR),
            ),
            (502, "gateway error".to_string(), Err(ERROR)),
        ] {
            let mut j = reserved_job();
            j["_pack"] = json!({"digest":HASH});
            j["url"] = json!(format!("https://itorrents.net/torrent/{HASH}.torrent"));
            with_http(
                move |req| {
                    assert_eq!(req.url().path(), "/v1/tasks");
                    assert_eq!(req.headers()["Idempotency-Key"], format!("{TAG}-add"));
                    let data: Value =
                        serde_json::from_slice(req.body().unwrap().as_bytes().unwrap()).unwrap();
                    assert_eq!(data, json!({"url":job()["url"],"destination_id":"folder"}));
                    Ok(axum::http::Response::builder()
                        .status(code)
                        .body(body.clone())
                        .unwrap()
                        .into())
                },
                || assert_eq!(create(&mut j), expect),
            );
            assert!(j["_xl"]["id"].is_null());
        }
        with_http(
            |_| reply(json!({"operation":{"status":"failed"}})),
            || assert_eq!(receipt(&mut reserved_job()), Err(super::FAILED)),
        );
    })
}

#[test]
fn rejects_mismatched_or_unsafe_receipts_before_task_control() {
    let mut bad = confirmed_job();
    bad["_xl"]["id"] = json!("../other");
    with_env(&[("XUNLEI_API_KEY", "test")], || {
        with_http(
            |_| panic!("unsafe task id"),
            || assert_eq!(receipt(&mut bad), Err(ERROR)),
        );
        for reason in [
            "id",
            "destination_id",
            "url",
            "empty",
            "digest",
            "hash",
            "status",
        ] {
            let mut task = matching_task();
            let mut j = confirmed_job();
            match reason {
                "empty" => {
                    j["_xl"]["dest"] = json!("");
                    task["destination_id"] = json!("");
                }
                "digest" => j["_xl"]["digest"] = json!("different"),
                "hash" => j["hash"] = json!("different"),
                _ => task[reason] = json!("wrong"),
            }
            with_http(
                move |req| {
                    assert_eq!(req.method(), "GET");
                    reply(task.clone())
                },
                || assert_eq!(control(&mut j, "deleteTask"), Err(ERROR), "{reason}"),
            );
        }
    })
}

#[test]
fn reports_bounded_progress_and_maps_only_supported_control_actions() {
    let mut j = confirmed_job();
    j["hash"] = json!(HASH);
    assert_eq!(control(&mut reserved_job(), "stop"), Err(ERROR));
    with_env(&[("XUNLEI_API_KEY", "test")], || {
        for (remote, local, percent, progress) in [
            ("paused", "pausedDL", 25, 0.25),
            ("pending", "queuedDL", -10, 0.0),
            ("error", "error", 0, 0.0),
            ("running", "downloading", 130, 0.9999),
            ("complete", "stoppedUP", 70, 1.0),
        ] {
            let mut task = matching_task();
            task["status"] = json!(remote);
            task["progress"] = json!(percent);
            with_http(
                move |_| reply(task.clone()),
                || {
                    let row = receipt(&mut j).unwrap();
                    assert_eq!(row["state"], local);
                    assert_eq!(row["progress"].as_f64(), Some(progress));
                    assert_eq!(row["hash"], HASH);
                    assert_eq!(row["dlspeed"], 1200);
                },
            );
        }
        let mut unsafe_error = matching_task();
        unsafe_error["status"] = json!("error");
        unsafe_error["params"] = json!({"error":"https://example.com?token=secret"});
        unsafe_error["message"] = json!("private path /data/");
        with_http(
            move |_| reply(unsafe_error.clone()),
            || {
                let receipt = receipt(&mut j).unwrap();
                assert_eq!(receipt["detail"], "迅雷 · 下载失败");
                assert!(!receipt.to_string().contains("secret"));
            },
        );
        for (action, method, suffix) in [
            ("retry", "", ""),
            ("startTask", "POST", "/resume"),
            ("stop", "POST", "/pause"),
            ("deleteTask", "DELETE", ""),
            ("unknown", "", ""),
        ] {
            let mut seen = false;
            with_http(
                move |req| {
                    if !seen {
                        assert_eq!(
                            req.timeout().copied(),
                            Some(std::time::Duration::from_secs(6))
                        );
                        seen = true;
                        assert_eq!(req.method(), "GET");
                        return reply(matching_task());
                    }
                    assert_eq!(
                        req.timeout().copied(),
                        Some(std::time::Duration::from_secs(35))
                    );
                    assert_eq!(req.method(), method);
                    assert_eq!(req.url().path(), format!("/v1/tasks/Task_-123{suffix}"));
                    assert_eq!(req.headers()["Idempotency-Key"].as_bytes().len(), 32);
                    reply(json!({"operation":{"status":"confirmed"}}))
                },
                || {
                    assert_eq!(
                        control(&mut j, action),
                        if action == "unknown" {
                            Err(ERROR)
                        } else {
                            Ok(())
                        }
                    )
                },
            );
        }
    })
}

#[test]
fn observations_require_a_live_device_and_track_writes_when_bytes_are_unknown() {
    let root = tempdir().unwrap();
    let stage = root.path().canonicalize().unwrap();
    fs::write(stage.join(".media-subscriptions-root"), []).unwrap();
    let folder = stage.join(TAG);
    fs::create_dir(&folder).unwrap();
    let file = folder.join("episode.mkv.xltd");
    fs::write(&file, b"data").unwrap();
    assert!(super::observed(&reserved_job()).is_err());
    with_env(
        &[
            ("XUNLEI_STAGE", stage.to_str().unwrap()),
            ("XUNLEI_API_KEY", "test"),
        ],
        || {
            for mode in ["offline", "logged_out", "running", "queued", "redirected"] {
                if mode == "redirected" {
                    fs::rename(&folder, stage.join("other")).unwrap();
                    std::os::unix::fs::symlink(stage.join("other"), &folder).unwrap();
                }
                with_http(
                    move |r| match r.url().path() {
                        "/v1/device" => {
                            reply(json!({"online":mode!="offline","logged_in":mode!="logged_out"}))
                        }
                        "/v1/tasks/Task_-123" => {
                            let mut task = matching_task();
                            task["speed_bytes_per_second"] = json!(0);
                            if mode == "queued" {
                                task["status"] = json!("pending");
                            }
                            reply(task)
                        }
                        other => panic!("{other}"),
                    },
                    || {
                        let first = super::observed(&confirmed_job());
                        match mode {
                            "queued" => assert_eq!(first.unwrap()["state"], "queuedDL"),
                            "running" => {
                                fs::write(&file, vec![8u8; 131072]).unwrap();
                                let second = super::observed(&confirmed_job()).unwrap();
                                assert_ne!(first.unwrap()["completed"], second["completed"]);
                            }
                            _ => assert!(first.is_err()),
                        }
                    },
                );
            }
        },
    );
}

#[test]
fn anime_upgrade_never_relays_private_or_unverified_feed_urls() {
    let mut j = json!({"movieId":"media","tag":"upgrade-0123456789abcdef0123456789abcdef","kind":"anime","_selectFeature":{"kind":"anime"},"_expected":HASH,"url":format!("https://mikanani.me/Download/20230101/{HASH}.torrent")});
    let data = b"d4:infod4:name3:abcee";
    let m = upgrade_magnet(&j, data).unwrap();
    assert_eq!(m, format!("magnet:?xt=urn:btih:{HASH}"));
    assert_eq!(
        upgrade_magnet(&j, b"d4:infod7:privatei0eee"),
        Some(m.clone())
    );
    assert!(upgrade_magnet(&j, b"d4:infod7:privatei1eee").is_none());
    assert!(upgrade_magnet(&j, b"not a torrent").is_none());
    for url in [
        "https://unknown.invalid/file.torrent",
        "https://anibt.net/api/torrent/rel_abc.torrent?key=private",
        "https://mikanani.me/Download/20230101/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.torrent",
    ] {
        j["url"] = json!(url);
        assert!(upgrade_magnet(&j, data).is_none());
    }
    j["url"] = json!(m);
    assert_eq!(public_hash(&j).as_deref(), Some(HASH));
    let mut bad = j.clone();
    bad["tag"] = json!("upgrade-incomplete");
    assert_eq!(public_hash(&bad), None);
    bad = j.clone();
    bad["_selectFeature"]["kind"] = json!("movie");
    assert_eq!(public_hash(&bad), None);
    j["private"] = json!(true);
    assert!(public_hash(&j).is_none());
}
