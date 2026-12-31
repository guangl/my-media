use super::{REJECTED, job, task, with_media, xunlei_upgrade};
use crate::{
    downloads::Qb,
    merge, now,
    quality::{
        failover::{self, Availability},
        transaction::Work,
    },
    recovery,
    support::{reply, with_env, with_http},
};
use serde_json::{Value, json};
use std::fs;

#[test]
fn ranking_uses_recent_confirmations_and_only_active_stall_aliases() {
    let time = now();
    let mut st = json!({
        "_upgrades":{"k":{"ref":"show","_parkedUntil":time+100,"speed":50000,"progress":0.1,"version":{"title":"Demo"}}},
        "_quality":{
            "available":{"old":time-21600,"recent":time},
            "rejected":{"k":{"ref":"show","attempts":{"unknown":{"at":time,"reason":"下载停滞"}}}}
        }
    });
    let hints = Availability::for_work(&st, "k", time, &json!("show"));
    let version = json!({"title":"DEMO"});
    assert_eq!(hints.rank(&Value::Null, &version, "old"), 1);
    assert_eq!(hints.rank(&Value::Null, &version, "recent"), 2);
    assert_eq!(hints.retry_at("unknown"), time + 3600);
    for (reason, until, title, rank) in [
        ("下载停滞", time + 600, "demo", 0),
        ("核验未通过", time + 600, "demo", 1),
        ("下载停滞", time - 1, "demo", 1),
        ("下载停滞", time + 600, "", 1),
        ("下载停滞", time + 600, "other", 1),
    ] {
        let history = json!({"attempts":{"alias":{"reason":reason}},"cooldown":{"alias":until},"versions":{"alias":title}});
        assert_eq!(hints.rank(&history, &version, "candidate"), rank);
    }
    let hash = "a".repeat(40);
    for date in ["", "2026a"] {
        let release = json!({"url":format!("https://mikanani.me/Download/{date}/{hash}.torrent")});
        assert_eq!(Availability::digest(&release), None);
    }
    let q = &mut st["_quality"];
    failover::confirmed(q, &json!({"_expected":hash}));
    assert!(q["available"]["old"].is_null());
    assert_eq!(q["available"]["recent"], time);
    assert!(q["available"][&hash].is_number());
    let imported = json!({"versions":{"alias":"demo"},"retrySince":time});
    assert!(!failover::excluded(
        &imported,
        &Value::Null,
        &Value::Null,
        "Demo",
        "alias"
    ));
}

#[test]
fn alternate_preserves_the_only_partial_when_search_is_unsafe_or_exhausted() {
    let saved = json!({"_expected":"a".repeat(40),"_parkedUntil":now()+300,"progress":0.2,"title":"original"});
    for patch in [
        json!({"_parkedUntil":null}),
        json!({"progress":0.0}),
        json!({"progress":0.8}),
        json!({"progress":null}),
        json!({"_expected":"invalid"}),
        json!({"_searches":2}),
    ] {
        let mut st = json!({"_upgrades":{"k":saved}});
        merge(&mut st["_upgrades"]["k"], patch);
        let before = st.clone();
        assert!(!failover::seek_alternate(&mut st, "k"));
        assert_eq!(st, before);
    }
    let mut st = json!({"_upgrades":{"k":saved},"_quality":{"standby":{"k":saved},"switch":{"k":{"count":2}}}});
    st["_upgrades"]["k"]["_expected"] = json!("b".repeat(40));
    st["_upgrades"]["k"]["version"] = json!({"title":"candidate"});
    assert!(!failover::seek_alternate(&mut st, "k"));
    assert_eq!(
        failover::reject(&mut st, "k", "下载停滞"),
        json!({"waiting":true})
    );
    assert_eq!(st["_upgrades"]["k"]["_expected"], saved["_expected"]);
    assert_eq!(st["_quality"]["retry"]["k"], saved["_parkedUntil"]);
    assert!(st["_quality"]["standby"]["k"].is_null());
}

#[test]
fn scheduling_uses_only_due_waiters_and_a_valid_poll_deadline() {
    let st = json!({"_upgrades":{"active":{}},"_quality":{"later":{"active":true,"omitted":false,"future":true},"retry":{"future":200}}});
    assert!(!failover::waiting(&st, 199));
    assert!(failover::waiting(&st, 200));
    let j = json!({"progress":0.0,"speed":0,"at":80,"_watch":{"since":150,"window":0}});
    assert_eq!(failover::next_poll(&j, 200), 230);
    let t = json!({"state":"stalledDL","num_seeds":0,"availability":0.0,"progress":0.1,"downloaded":0,"completed":0});
    assert_eq!(failover::window_for(&t, 900, true), 300);
}

#[test]
fn slow_watch_restarts_after_invalid_or_regressing_samples() {
    let mut t = json!({"state":"downloading","progress":0.1,"completed":100});
    for speed in [Value::Null, json!(-1)] {
        t["dlspeed"] = speed;
        let mut j = json!({"_slowWatch":{"since":1}});
        assert!(!failover::slow_due(&mut j, &t, 100));
        assert!(j["_slowWatch"].is_null());
    }
    t["dlspeed"] = json!(1);
    for (since, bytes) in [(101, 100), (0, 101)] {
        let mut j =
            json!({"_slowWatch":{"kind":"completed","since":since,"last":90,"bytes":bytes}});
        assert!(!failover::slow_due(&mut j, &t, 100));
        assert_eq!(
            j["_slowWatch"],
            json!({"kind":"completed","since":100,"last":100,"bytes":100})
        );
    }
    t["completed"] = Value::Null;
    for mut j in [json!({}), json!({"_xl":{}})] {
        assert!(!failover::slow_due(&mut j, &t, 100));
        assert!(j["_slowWatch"].is_null());
    }
}

#[test]
fn stopping_rechecks_speed_and_drops_expired_measurements_when_offline() {
    with_media(|app, _, _| {
        let mut work = Work::fixture(app);
        let qb = Qb::disconnected();
        for (speed, completed, keep) in [
            (1, json!(1), true),
            (16384, json!(1), false),
            (1, Value::Null, false),
        ] {
            let t =
                json!({"state":"downloading","progress":0.1,"dlspeed":speed,"completed":completed});
            let mut st = json!({"_upgrades":{"k":{"_stopping":true,"_slowStop":true,"_watch":{"point":recovery::point(&t)}}}});
            assert_eq!(
                failover::stalled(&mut work, &mut st, &qb, "k", &t),
                Ok(false)
            );
            assert_eq!(st["_upgrades"]["k"]["_stopping"] == true, keep);
        }
        let mut st = json!({"_upgrades":{"k":{"_stopping":true}}});
        assert_eq!(
            failover::stalled(&mut work, &mut st, &qb, "k", &json!({"state":"pausedDL"})),
            Ok(true)
        );
        let t = json!({"state":"downloading","progress":0.1,"dlspeed":1,"completed":200});
        for (xl, standby, enabled) in [
            (false, false, true),
            (true, true, true),
            (true, false, false),
        ] {
            let mut st = json!({"_quality":{"later":{"waiting":true}},"_upgrades":{"k":{"_slowWatch":{"kind":"completed","since":now()-650,"last":now(),"bytes":100}}}});
            if xl {
                st["_upgrades"]["k"]["_xl"] = json!({});
            }
            if standby {
                st["_quality"]["standby"]["k"] = json!({});
            }
            with_env(
                &[("QB_URL", if enabled { "http://localhost:8080" } else { "" })],
                || {
                    with_http(
                        |req| {
                            assert_eq!(req.url().path(), "/api/v2/transfer/info");
                            reply(json!({"connection_status":"disconnected"}))
                        },
                        || {
                            assert_eq!(
                                failover::stalled(&mut work, &mut st, &qb, "k", &t),
                                Ok(false)
                            );
                        },
                    );
                },
            );
            assert!(st["_upgrades"]["k"]["_slowWatch"].is_null());
        }
    });
}

#[test]
fn shorter_grace_period_starts_fresh_and_stop_requires_a_matching_ack() {
    with_media(|app, _, item| {
        let mut t = task("upgrade-1", "stalledDL");
        merge(
            &mut t,
            json!({"dlspeed":0,"progress":0.0,"num_seeds":0,"availability":0.0,"completed":0,"downloaded":0}),
        );
        for case in ["shorter", "limit", "missing", "changed"] {
            let mut j = job(&item);
            merge(
                &mut j,
                json!({"_expected":t["hash"],"_watch":{"since":now()-301,"last":now(),"window":if case=="shorter"{300}else{45},"point":recovery::point(&t)}}),
            );
            if case == "limit" {
                j["_switches"] = json!(2);
            }
            let mut st = app.read();
            st["_quality"]["later"]["waiting"] = json!(true);
            st["_upgrades"]["k"] = j;
            let mut stopped = false;
            let mut current = t.clone();
            with_http(
                move |req| match req.url().path() {
                    "/api/v2/transfer/info" => reply(json!({"connection_status":"connected"})),
                    "/api/v2/torrents/info" if stopped && case == "missing" => reply(json!([])),
                    "/api/v2/torrents/info" => reply(json!([current])),
                    "/api/v2/torrents/stop" if matches!(case, "missing" | "changed") => {
                        stopped = true;
                        current["state"] = json!("stoppedDL");
                        current["completed"] = json!(1);
                        reply(json!({}))
                    }
                    path => panic!("{case}: {path}"),
                },
                || {
                    let qb = Qb::connect(10).unwrap();
                    assert_eq!(
                        failover::stalled(&mut Work::fixture(app), &mut st, &qb, "k", &t),
                        Ok(false)
                    );
                },
            );
            let j = &st["_upgrades"]["k"];
            match case {
                "shorter" => {
                    assert_eq!(j["_watch"]["window"], 45);
                    assert!(crate::num(&j["_watch"]["since"]) > now() - 60);
                }
                "limit" => assert!(j["_watch"].is_null()),
                _ => assert_eq!(j["_stopping"], true),
            }
        }
    });
}

#[test]
fn slow_xunlei_keeps_running_until_qb_can_accept_the_same_hash() {
    with_media(|app, _, item| {
        let t = json!({"state":"downloading","progress":0.1,"dlspeed":1,"completed":200});
        for case in ["unavailable", "offline", "duplicate"] {
            let mut j = xunlei_upgrade(&item);
            j["_slowWatch"] =
                json!({"kind":"completed","since":now()-650,"last":now(),"bytes":100});
            let mut st = json!({"_quality":{"later":{"waiting":true}},"_upgrades":{"k":j}});
            with_http(
                move |req| match req.url().path() {
                    "/api/v2/torrents/info" if case == "unavailable" => Err("不可用"),
                    "/api/v2/torrents/info" if case == "duplicate" => {
                        reply(json!([task("other", "downloading")]))
                    }
                    "/api/v2/torrents/info" => reply(json!([])),
                    "/api/v2/transfer/info" => reply(
                        json!({"connection_status":if case=="offline"{"disconnected"}else{"connected"}}),
                    ),
                    path => panic!("{case}: {path}"),
                },
                || {
                    assert_eq!(
                        failover::stalled(
                            &mut Work::fixture(app),
                            &mut st,
                            &Qb::disconnected(),
                            "k",
                            &t
                        ),
                        Ok(false)
                    );
                },
            );
            assert!(st["_upgrades"]["k"]["_stopping"].is_null());
            assert!(st["_upgrades"]["k"]["_slowWatch"]["rate"].is_number());
        }
    });
}

#[test]
fn overflow_rechecks_queue_state_and_bytes_on_both_sides_of_checkpoint() {
    with_media(|app, root, item| {
        let mount = root.join("xl");
        fs::create_dir_all(mount.join(REJECTED)).unwrap();
        fs::write(mount.join(".media-subscriptions-root"), "").unwrap();
        with_env(
            &[
                ("XUNLEI_STAGE", mount.to_str().unwrap()),
                ("XUNLEI_API_KEY", "test"),
            ],
            || {
                let mut initial = app.read();
                initial["live"] = json!(true);
                initial["_upgrades"]["k"] = xunlei_upgrade(&item);
                initial["_upgrades"]["k"]["at"] = json!(now() - 120);
                for i in 0..5 {
                    initial["_upgrades"][i.to_string()] = json!({"_xl":{"id":i},"state":"下载中"});
                }
                for case in [
                    "stopping",
                    "speed",
                    "bytes",
                    "missing",
                    "disabled",
                    "unavailable",
                    "active",
                    "written",
                    "late_active",
                    "late_write",
                ] {
                    let mut st = initial.clone();
                    let mut t =
                        json!({"state":"queuedDL","progress":0.0,"dlspeed":0,"downloaded":0});
                    match case {
                        "stopping" => st["_upgrades"]["k"]["_stopping"] = json!(true),
                        "speed" => t["dlspeed"] = json!(1),
                        "bytes" => t["downloaded"] = json!(1),
                        "missing" => st["_upgrades"]["k"]["tag"] = json!("missing"),
                        _ => {}
                    }
                    let url = st["_upgrades"]["k"]["url"].clone();
                    let mut reads = 0;
                    let late = case.starts_with("late_");
                    with_env(
                        &[(
                            "QB_URL",
                            if case == "disabled" {
                                ""
                            } else {
                                "http://localhost:8080"
                            },
                        )],
                        || {
                            with_http(
                                move |req| match req.url().path() {
                                    "/api/v2/torrents/info" if case == "unavailable" => {
                                        Err("不可用")
                                    }
                                    "/api/v2/torrents/info" => reply(json!([])),
                                    "/api/v2/transfer/info" => {
                                        reply(json!({"connection_status":"connected"}))
                                    }
                                    "/v1/device" => reply(json!({"online":true,"logged_in":true})),
                                    "/v1/tasks/t" => {
                                        reads += 1;
                                        let changed = !late || reads == 2;
                                        let active =
                                            changed && matches!(case, "active" | "late_active");
                                        let written =
                                            changed && matches!(case, "written" | "late_write");
                                        reply(
                                            json!({"id":"t","destination_id":"dir","url":url,"status":if active{"running"}else{"pending"},"progress":0,"speed_bytes_per_second":0,"downloaded_bytes":if written{1}else{0}}),
                                        )
                                    }
                                    path => panic!("{case}: {path}"),
                                },
                                || {
                                    assert_eq!(
                                        failover::rebalance(
                                            &mut Work::fixture(app),
                                            &mut st,
                                            "k",
                                            &t
                                        ),
                                        Ok(late),
                                        "{case}"
                                    );
                                },
                            );
                        },
                    );
                    assert_eq!(
                        st["_upgrades"]["k"]["_stopping"] == true,
                        case == "stopping"
                    );
                    assert!(st["_upgrades"]["k"]["_rebalance"].is_null());
                    assert!(st["_upgrades"]["k"]["transferDetail"].is_null());
                }
            },
        );
    });
}

#[test]
fn xunlei_handoff_waits_for_pause_and_parks_a_partial_after_the_last_search() {
    with_media(|app, _, item| {
        with_env(&[("XUNLEI_API_KEY", "test")], || {
            for case in ["running", "empty", "exhausted"] {
                let mut j = xunlei_upgrade(&item);
                merge(
                    &mut j,
                    json!({"_stopping":true,"_rebalance":case=="running","_slowStop":case!="running","progress":if case=="empty"{0.0}else{0.2},"_searches":2}),
                );
                let url = j["url"].clone();
                let mut st = app.read();
                st["_upgrades"]["k"] = j;
                with_http(
                    move |req| match req.url().path() {
                        "/api/v2/torrents/info" => reply(json!([])),
                        "/v1/tasks/t" => reply(
                            json!({"id":"t","destination_id":"dir","url":url,"status":if case=="running"{"running"}else{"paused"},"progress":if case=="empty"{0}else{20},"speed_bytes_per_second":0}),
                        ),
                        "/api/v2/torrents/add" if case == "empty" => reply(json!({})),
                        path => panic!("{case}: {path}"),
                    },
                    || {
                        assert_eq!(
                            failover::download_failed(
                                &mut Work::fixture(app),
                                &mut st,
                                "k",
                                "下载停滞"
                            ),
                            Ok(json!({"waiting":true}))
                        );
                    },
                );
                let j = &st["_upgrades"]["k"];
                assert_eq!(j["_xl"].is_null(), case == "empty");
                assert_eq!(j["_parkedUntil"].is_number(), case == "exhausted");
                assert_eq!(j["_stopping"] == true, case == "running");
            }
        });
    });
}
