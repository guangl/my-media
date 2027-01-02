use super::{cancel, capacity, enabled, missing, observe, point, reconcile, seconds, tick};
use crate::{
    Acquisition, Result,
    downloads::{
        Qb,
        tests::{HASH, SECOND, TORRENT, local_task, mounted, raw},
        torrent_hash,
    },
    merge, now, s,
    season_packs::tests as packs,
    support::{reply, with_env, with_http},
};
use serde_json::{Value, json};
use std::{
    fs,
    sync::{Arc, Mutex},
};
#[test]
fn progress_or_a_long_poll_gap_resets_the_window() {
    let mut j = json!({});
    let mut t = json!({"state":"stalledDL","progress":0.1,"dlspeed":0,"downloaded":100});
    assert!(!observe(&mut j, &t, 10, 100));
    t["downloaded"] = json!(101);
    assert!(!observe(&mut j, &t, 10, 110));
    assert!(!observe(&mut j, &t, 10, 300));
    assert!(observe(&mut j, &t, 10, 310));
    j["_switches"] = json!(2);
    assert!(!observe(&mut j, &t, 10, 330));
}
fn old(state: &str) -> Value {
    local_task("old", HASH, state)
}
fn new(state: &str) -> Value {
    let mut t = local_task("new", SECOND, state);
    if state == "uploading" || state.ends_with("UP") {
        t["progress"] = json!(1)
    }
    t
}
fn initial(service: &Acquisition) -> Value {
    let mut st = service.read();
    st["jobs"] = json!({});
    st["history"] = json!({});
    st["live"] = json!(true);
    st["shows"]["s"] = json!({"title":"Example","enabled":true,"kind":"anime","season":1,"start":1,"feeds":[{"url":"https://feed.invalid/rss"}]});
    st["jobs"]["old"] = json!({"tag":"old","key":"s","n":1,"state":"异常","hash":HASH});
    st
}
fn swap(service: &Acquisition, phase: &str, reason: &str) -> Value {
    let mut st = initial(service);
    st["jobs"]["old"]["_swap"] = json!({"phase":phase,"reason":reason,"point":point(&old("stalledDL")),"at":now(),"next":{"tag":"new","key":"s","n":1,"_expected":SECOND}});
    st
}

#[test]
fn switch_limits_ignore_children_and_account_for_standby_submissions() {
    assert!(!super::eligible_source(&json!({"_file":{}}), &[], HASH));
    with_env(
        &[("QB_STALL_SECONDS", "0"), ("QB_RETRY_SECONDS", "0")],
        || {
            assert_eq!(seconds("QB_STALL_SECONDS"), 0);
            assert_eq!(seconds("QB_RETRY_SECONDS"), 5);
        },
    );
    let mut j = json!({});
    assert!(!observe(&mut j, &old("error"), 0, 50));
    assert!(!observe(&mut j, &old("downloading"), 30, 50));
    assert!(!observe(&mut j, &old("stoppedDL"), 30, 50));
    j["_retryAfter"] = json!(55);
    assert!(!observe(&mut j, &old("error"), 30, 50));
    assert!(observe(&mut j, &old("error"), 30, 55));
    let mut st = json!({"jobs":{}});
    for i in 0..4 {
        st["jobs"][i.to_string()] = json!({"at":now()});
    }
    st["jobs"]["child"] = json!({"at":now(),"_parentTag":"0","state":"完成"});
    assert!(capacity(&st));
    st["jobs"]["child"]["state"] = json!("异常");
    assert!(!capacity(&st));
    st["jobs"]["child"]["at"] = json!(now() - 1000);
    st["jobs"]["0"]["_swap"]["next"]["at"] = json!(now());
    assert!(!capacity(&st));
}

#[test]
fn suppresses_replacement_for_paused_protected_or_duplicate_episodes() {
    mounted(|service, _| {
        let st = initial(&service);
        let j = &st["jobs"]["old"];
        assert!(missing(&st, j));
        for (pointer, value) in [
            ("/live", json!(false)),
            ("/shows/s/enabled", json!(false)),
            ("/jobs/old/_manual", json!(true)),
            ("/jobs/old/state", json!("完成")),
            ("/shows/s/locked", json!([1])),
            ("/shows/s/skip", json!([1])),
            ("/history/s/1", json!({})),
        ] {
            let mut changed = st.clone();
            let mut node = &mut changed;
            for key in pointer[1..].split('/') {
                node = &mut node[key];
            }
            *node = value;
            assert!(!enabled(&changed, &changed["jobs"]["old"]), "{pointer}");
            assert!(!missing(&changed, &changed["jobs"]["old"]));
        }
        let mut changed = st.clone();
        changed["jobs"]["duplicate"] = j.clone();
        assert!(!missing(&changed, j));
        with_env(&[("STAGE", "/missing")], || assert!(!missing(&st, j)));
        with_env(&[("LIBRARY", "/missing")], || assert!(!missing(&st, j)));
    });
}

#[test]
fn cancellation_waits_for_a_stopped_or_completed_standby() {
    mounted(|service, _| {
        let qb = Qb::connect(1).unwrap();
        for (before, after, ok) in [
            ("stoppedDL", "", true),
            ("pausedUP", "", true),
            ("downloading", "pausedDL", true),
            ("downloading", "uploading", true),
            ("downloading", "downloading", false),
        ] {
            let mut st = swap(&service, "offer", "idle");
            with_http(
                move |req| {
                    assert_ne!(after, "");
                    if req.url().path().ends_with("/stop") {
                        return raw("");
                    }
                    reply(json!([new(after)]))
                },
                || {
                    assert_eq!(cancel(&mut st, &qb, "old", &[new(before)]).is_ok(), ok);
                    assert_eq!(st["jobs"]["old"]["_swap"].is_null(), ok);
                    if ok {
                        assert_eq!(st["jobs"]["new"]["state"], "取消");
                    }
                },
            );
        }
    })
}

// Repeat the same snapshot until qB confirms an action. The assertions check
// both the persisted phase and the exact sequence of start/stop requests.
fn run(
    service: &Acquisition,
    st: &mut Value,
    tasks: Vec<Value>,
    online: bool,
    expected: &str,
    actions: &[&str],
) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let calls = log.clone();
    let qb = Qb::connect(1).unwrap();
    with_http(
        move |req| match req.url().path() {
            "/api/v2/torrents/info" => reply(json!(tasks)),
            "/api/v2/torrents/files" if tasks[1]["size"] == 0 => reply(json!([])),
            "/api/v2/torrents/files" => {
                reply(json!([{"name":"Ocean.mkv","size":12,"priority":1,"index":0}]))
            }
            "/api/v2/transfer/info" => {
                reply(json!({"connection_status":if online{"connected"}else{"disconnected"}}))
            }
            path => {
                let form = std::str::from_utf8(req.body().unwrap().as_bytes().unwrap()).unwrap();
                let target = if form.contains(HASH) {
                    "old"
                } else {
                    assert!(form.contains(SECOND));
                    "new"
                };
                calls
                    .lock()
                    .unwrap()
                    .push(format!("{} {target}", path.rsplit('/').next().unwrap()));
                raw("")
            }
        },
        || reconcile(service, st, "old", &qb).unwrap(),
    );
    assert_eq!(*log.lock().unwrap(), actions);
    if matches!(expected, "取消" | "等待下载器") {
        assert!(st["jobs"]["old"]["_swap"].is_null());
        assert_eq!(st["jobs"]["new"]["state"], expected);
        assert_eq!(
            st["jobs"]["old"]["state"] == "取消",
            expected == "等待下载器"
        );
    } else {
        assert_eq!(st["jobs"]["old"]["_swap"]["phase"], expected);
    }
}

#[test]
fn checks_offer_ownership_freshness_and_progress_before_stopping() {
    mounted(|service, _| {
        let ready = vec![old("stalledDL"), new("pausedDL")];
        let start = swap(&service, "offer", "idle");
        run(&service, &mut start.clone(), vec![], true, "offer", &[]);
        let mut expired = start.clone();
        expired["jobs"]["old"]["_swap"]["at"] = json!(0);
        run(&service, &mut expired, vec![], true, "取消", &[]);
        for mutate in [
            "cancel", "disabled", "file", "busy", "offline", "changed", "paused", "complete",
        ] {
            let mut st = start.clone();
            let mut tasks = ready.clone();
            match mutate {
                "cancel" => st["jobs"]["old"]["_swap"]["cancel"] = json!(true),
                "disabled" => st["shows"]["s"]["enabled"] = json!(false),
                "file" => st["jobs"]["old"]["_swap"]["next"]["_file"] = json!({}),
                "busy" => st["jobs"]["dup"] = st["jobs"]["old"].clone(),
                "changed" => tasks[0]["progress"] = json!(0.4),
                "paused" => tasks[0] = old("pausedDL"),
                "complete" => tasks[1] = new("uploading"),
                _ => {}
            }
            run(&service, &mut st, tasks, mutate != "offline", "取消", &[]);
        }
        for state in ["stalledDL", "error"] {
            run(
                &service,
                &mut start.clone(),
                vec![old(state), new("pausedDL")],
                true,
                "stop",
                &["stop old"],
            );
        }
        for reason in ["source", "unusable", "selection"] {
            let mut st = swap(&service, "offer", reason);
            run(
                &service,
                &mut st,
                vec![new("pausedDL")],
                true,
                "start",
                &["start new"],
            );
        }
        let mut st = swap(&service, "offer", "source");
        run(
            &service,
            &mut st,
            vec![old("pausedDL"), new("pausedDL")],
            true,
            "取消",
            &[],
        );
    })
}

#[test]
fn resumes_or_restores_after_each_interrupted_transition() {
    mounted(|service, _| {
        let ready = vec![old("pausedDL"), new("pausedDL")];
        let mut expired = swap(&service, "stop", "idle");
        expired["jobs"]["old"]["_swap"]["at"] = json!(0);
        run(&service, &mut expired, vec![], true, "取消", &[]);
        for reject in ["missing", "progress", "busy", "offline", "file"] {
            let mut st = swap(&service, "stop", "error");
            let mut tasks = ready.clone();
            match reject {
                "missing" => {
                    tasks.pop();
                }
                "progress" => tasks[0]["downloaded"] = json!(3),
                "busy" => st["jobs"]["duplicate"] = st["jobs"]["old"].clone(),
                "file" => st["jobs"]["old"]["_swap"]["next"]["_file"] = json!({}),
                _ => {}
            }
            run(
                &service,
                &mut st,
                tasks,
                reject != "offline",
                "restoring",
                &["start old"],
            );
        }
        for state in ["downloading", "uploading", "queuedDL", "allocating"] {
            run(
                &service,
                &mut swap(&service, "check", "idle"),
                vec![old("pausedDL"), new(state)],
                true,
                "等待下载器",
                &[],
            );
        }
        run(
            &service,
            &mut swap(&service, "start", "idle"),
            vec![old("downloading"), new("uploading")],
            true,
            "取消",
            &[],
        );
        run(
            &service,
            &mut swap(&service, "start", "idle"),
            vec![new("error")],
            true,
            "restore",
            &["stop new"],
        );
        let mut st = swap(&service, "start", "selection");
        st["jobs"]["old"]["_swap"]["at"] = json!(0);
        run(&service, &mut st, ready.clone(), true, "取消", &[]);
        run(
            &service,
            &mut swap(&service, "restore", "idle"),
            vec![new("uploading")],
            true,
            "取消",
            &[],
        );
        run(
            &service,
            &mut swap(&service, "restoring", "idle"),
            vec![old("downloading")],
            true,
            "取消",
            &[],
        );
        let mut st = swap(&service, "restoring", "idle");
        st["jobs"]["old"]["_swap"]["at"] = json!(0);
        run(&service, &mut st, ready, true, "取消", &[]);
        let mut st = swap(&service, "unknown", "idle");
        with_http(
            |_| reply(json!([])),
            || {
                assert_eq!(
                    reconcile(&service, &mut st, "old", &Qb::connect(1).unwrap()),
                    Err("无法核实换源阶段")
                )
            },
        );
    })
}

#[test]
fn tick_skips_stale_jobs_missing_tasks_and_recent_progress() {
    mounted(|service, _| {
        let qb = Qb::connect(1).unwrap();
        let mut st = initial(&service);
        st["live"] = json!(false);
        service.commit(&st).unwrap();
        tick(&service, &qb, &[]).unwrap();
        st["live"] = json!(true);
        st["jobs"]["old"]["_watch"] = json!({});
        service.commit(&st).unwrap();
        tick(&service, &qb, &[]).unwrap();
        assert!(service.read()["jobs"]["old"]["_watch"].is_object());
        let mut moving = old("downloading");
        moving["dlspeed"] = json!(1);
        tick(&service, &qb, &[moving]).unwrap();
        assert!(service.read()["jobs"]["old"]["_watch"].is_null());
        with_env(&[("QB_STALL_SECONDS", "0")], || {
            tick(&service, &qb, &[old("error")]).unwrap()
        });
        st["jobs"]["old"]["_manual"] = json!(true);
        service.commit(&st).unwrap();
        tick(&service, &qb, &[old("error")]).unwrap();
        let mut st = swap(&service, "offer", "source");
        st["jobs"]["old"]["_swap"]["cancel"] = json!(true);
        st["jobs"]["old"]["_swap"]["next"]["tag"] = json!("z");
        st["jobs"]["z"] = json!({"key":"s","n":1});
        service.commit(&st).unwrap();
        with_http(|_| reply(json!([])), || tick(&service, &qb, &[]).unwrap());
        assert_eq!(service.read()["jobs"]["z"]["state"], "取消");
    })
}

fn attempt(service: Arc<Acquisition>, variant: &'static str) -> Result<Value> {
    let mut st = initial(&service);
    let mut task = old("error");
    let url = if matches!(variant, "torrent" | "tried") {
        "https://feed.invalid/file.torrent".to_string()
    } else {
        format!("magnet:?xt=urn:btih:{SECOND}")
    };
    match variant {
        "pack" => merge(
            &mut st["jobs"]["old"],
            json!({"_pack":{},"_episodes":[1,2]}),
        ),
        "tried" => st["jobs"]["old"]["_tried"] = json!([torrent_hash(TORRENT)]),
        "duplicate" => st["jobs"]["dup"] = st["jobs"]["old"].clone(),
        "full" => fill_capacity(&mut st),
        "stalled" | "watch" => {
            task["state"] = json!("stalledDL");
            if variant == "stalled" {
                st["jobs"]["old"]["_watch"] =
                    json!({"since":now()-1000,"last":now(),"point":point(&task)})
            }
        }
        _ => {}
    }
    service.commit(&st)?;
    let copy = service.clone();
    let mut checked = false;
    let mut added = false;
    let snapshot = task.clone();
    with_http(
        move |req| match req.url().path() {
            "/api/v2/transfer/info" => {
                let online = variant != "offline" && !(checked && variant == "lost");
                checked = true;
                reply(json!({"connection_status":if online{"connected"}else{"disconnected"}}))
            }
            "/rss" => {
                let mut changed = copy.read();
                match variant {
                    "job" => changed["jobs"]["old"]["_manual"] = json!(true),
                    "show" => changed["shows"]["s"]["enabled"] = json!(false),
                    "history" => changed["history"]["s"]["1"] = json!({}),
                    "limit" => fill_capacity(&mut changed),
                    "empty" => return raw("<rss><channel/></rss>"),
                    _ => {}
                }
                copy.commit(&changed)?;
                raw(format!(
                    "<rss><channel><item><episode>1</episode><title>Show 1080p</title><link>{url}</link></item></channel></rss>"
                ))
            }
            "/file.torrent" => raw(TORRENT),
            "/api/v2/torrents/info" => {
                let mut current = snapshot.clone();
                match variant {
                    "progress" => current["downloaded"] = json!(100),
                    "case" => current["hash"] = json!(HASH.to_uppercase()),
                    "paused" => current["state"] = json!("pausedDL"),
                    "collision" => return reply(json!([current, new("pausedDL")])),
                    _ => {}
                }
                reply(json!([current]))
            }
            "/api/v2/torrents/add" => {
                assert!(!added);
                added = true;
                let durable = copy.read();
                let swap = &durable["jobs"]["old"]["_swap"];
                assert_eq!(swap["phase"], "offer");
                assert!(s(&swap["next"]["tag"]).starts_with("af-"));
                raw("Ok.")
            }
            path => panic!("{path}"),
        },
        || tick(&service, &Qb::connect(1)?, &[task]),
    )?;
    Ok(service.read()["jobs"]["old"].clone())
}
fn fill_capacity(st: &mut Value) {
    for n in 0..5 {
        st["jobs"][format!("x{n}")] = json!({"state":"完成","at":now()});
    }
}

#[test]
fn persists_offers_only_after_rechecking_capacity_state_and_downloader() {
    mounted(|service, _| {
        for variant in [
            "offline",
            "watch",
            "full",
            "duplicate",
            "pack",
            "tried",
            "empty",
            "job",
            "show",
            "history",
            "limit",
            "progress",
            "case",
            "paused",
            "collision",
            "lost",
            "error",
            "torrent",
            "stalled",
        ] {
            service
                .commit(&json!({"live":true,"jobs":{},"shows":{},"history":{},"events":[]}))
                .unwrap();
            let result = attempt(service.clone(), variant).unwrap();
            if matches!(variant, "error" | "torrent" | "stalled") {
                assert_eq!(result["_switches"], 1, "{variant}");
                assert_eq!(
                    result["_swap"]["reason"],
                    if variant == "stalled" {
                        "idle"
                    } else {
                        "error"
                    }
                );
                assert_eq!(
                    result["_swap"]["next"]["_expected"],
                    if variant == "torrent" {
                        torrent_hash(TORRENT).unwrap()
                    } else {
                        SECOND.to_owned()
                    }
                );
            } else {
                assert!(result["_swap"].is_null(), "{variant}");
            }
        }
    })
}

#[test]
fn standby_selects_the_feature_before_or_after_metadata_arrives() {
    mounted(|service, _| {
        for scenario in [
            "ready", "magnet", "empty", "later", "wait", "active", "expired",
        ] {
            let offer = !matches!(scenario, "later" | "wait" | "active" | "expired");
            let mut st = swap(&service, if offer { "offer" } else { "start" }, "idle");
            let j = &mut st["jobs"]["old"]["_swap"]["next"];
            j["_selectFeature"] = json!({"kind":"movie"});
            if scenario == "magnet" {
                j["url"] = json!(format!("magnet:?xt=urn:btih:{SECOND}"));
            }
            if scenario == "expired" {
                st["jobs"]["old"]["_swap"]["at"] = json!(0);
            }
            let mut standby = new(if scenario == "active" {
                "metaDL"
            } else {
                "pausedDL"
            });
            if matches!(scenario, "magnet" | "empty" | "wait") {
                standby["size"] = json!(0);
            }
            let tasks = vec![old(if offer { "stalledDL" } else { "stoppedDL" }), standby];
            let (phase, actions): (&str, &[&str]) = match scenario {
                "active" => ("等待下载器", &[]),
                "expired" => ("restoring", &["start old"]),
                "later" => ("check", &["start new"]),
                "wait" => ("start", &[]),
                "empty" => ("取消", &[]),
                _ => ("stop", &["stop old"]),
            };
            run(&service, &mut st, tasks, true, phase, actions);
            if matches!(scenario, "ready" | "later") {
                assert_eq!(
                    st["jobs"]["old"]["_swap"]["next"]["_wanted"],
                    json!([["Ocean.mkv", 12]])
                );
            }
        }
    });
}

#[test]
fn a_stalled_xunlei_pack_switches_only_the_unpublished_episode() {
    for scenario in ["stall", "failed", "same", "resumed", "writing", "moving"] {
        let failed = scenario != "stall";
        let same = scenario == "same";
        let recover = matches!(scenario, "resumed" | "writing" | "moving");
        mounted(|app, base| {
            let tag = "af-0123456789abcdef0123456789abcdef";
            let root = base.join("xl");
            fs::create_dir_all(root.join(tag)).unwrap();
            fs::write(root.join(".media-subscriptions-root"), []).unwrap();
            let mut show = packs::show();
            show["enabled"] = json!(true);
            let old = json!({"key":"s","tag":tag,"kind":"series","state":"downloading","speed":0,"n":1,"hash":HASH,"_expected":HASH,"url":format!("https://share.xfsub.org/torrent/2025/01/01/{HASH}.torrent"),"_pack":{"digest":HASH},"_episodes":[1,2],"_xl":{"id":"task1","dest":"dest","digest":HASH}});
            let mut st = initial(&app);
            st["jobs"] = json!({tag:old});
            st["shows"]["s"] = show;
            st["status"]["s"] = json!({"aired":[1,2]});
            st["history"]["s"]["1"] = json!({"path":"first.mkv"});
            assert!(missing(&st, &old));
            if scenario == "resumed" {
                st["jobs"][tag]["_qbOffered"] = json!(true);
            }
            if same {
                st["jobs"][tag]["_pack"] = json!({"digest":HASH,"root":"Season","ref":"tvmaze:42","season":2,"alias":"12.3: Some Name","sizes":{"12.3.Some.Name.S02EP01.mkv":1048576,"12.3.Some.Name.S02EP02.mp4":1048576}});
            }
            if failed {
                merge(
                    &mut st["jobs"][tag],
                    json!({"state":"异常","error":crate::xunlei::DOWNLOAD_FAILED}),
                );
                if !same {
                    super::request(&mut st, tag).unwrap();
                }
            }
            app.commit(&st).unwrap();
            let bytes = packs::sample();
            let hash = if same {
                HASH.to_owned()
            } else {
                torrent_hash(&bytes).unwrap()
            };
            let html = format!(
                r#"<table><tr><td><a title="12.3 Some Name S02" href="magnet:?xt=urn:btih:{hash}">Link</a></td><td title="987 Bytes">Size</td><td>Date</td><td>2</td></tr></table>"#
            );
            let service = app.clone();
            let mut added = false;
            let mut filtered = false;
            let mut paused = false;
            let mut started = false;
            let mut checks = 0;
            with_env(
                &[
                    ("XUNLEI_STAGE", root.to_str().unwrap()),
                    ("XUNLEI_API_KEY", "key"),
                    ("VIDEO_SEASON_PACKS", "1"),
                ],
                || {
                    with_http(
                        move |r| match r.url().path() {
                            "/v1/device" => reply(json!({"online":true,"logged_in":true})),
                            "/v1/tasks/task1" => {
                                if added {
                                    checks += 1;
                                }
                                let speed = if scenario == "moving"
                                    || scenario == "writing" && checks > 1
                                {
                                    512
                                } else {
                                    0
                                };
                                reply(
                                    json!({"id":"task1","destination_id":"dest","status":if failed && !(scenario=="resumed" && checks>1) {"error"} else if paused {"paused"}else{"running"},"speed_bytes_per_second":speed,"progress":91,"url":format!("magnet:?xt=urn:btih:{HASH}")}),
                                )
                            }
                            "/v1/tasks/task1/pause" => {
                                assert!(filtered && !started && !failed);
                                paused = true;
                                reply(json!({"operation":{"status":"confirmed"}}))
                            }
                            "/shows/42" => reply(packs::doc()),
                            "/search/Some%20Name/0/1/seeders" => raw(html.clone()),
                            path if path.ends_with(".torrent") => raw(bytes.clone()),
                            "/api/v2/transfer/info" => {
                                reply(json!({"connection_status":"connected"}))
                            }
                            "/api/v2/torrents/info" => {
                                let mut tasks = if same {
                                    vec![]
                                } else {
                                    vec![local_task(tag, HASH, "stoppedDL")]
                                };
                                if added {
                                    let st = service.read();
                                    let next = &st["jobs"][tag]["_swap"]["next"];
                                    assert_eq!(next["_episodes"], json!([2]));
                                    tasks.push(local_task(
                                        s(&next["tag"]),
                                        &hash,
                                        if started { "downloading" } else { "stoppedDL" },
                                    ));
                                }
                                reply(json!(tasks))
                            }
                            "/api/v2/torrents/add" => {
                                assert!(!added && !paused);
                                assert_ne!(scenario, "moving");
                                added = true;
                                raw("Ok.")
                            }
                            "/api/v2/torrents/files" => reply(json!([
                                {"index":9,"name":"Season/12.3.Some.Name.S02EP01.mkv","size":1048576,"priority":if filtered{0}else{1}},
                                {"index":3,"name":"Season/12.3.Some.Name.S02EP02.mp4","size":1048576,"priority":1}
                            ])),
                            "/api/v2/torrents/filePrio" => {
                                let body = r.body().unwrap().as_bytes().unwrap();
                                assert_eq!(body, format!("hash={hash}&id=9&priority=0").as_bytes());
                                filtered = true;
                                raw("")
                            }
                            "/api/v2/torrents/start" => {
                                assert!(filtered && (paused || failed) && !recover);
                                started = true;
                                raw("")
                            }
                            other => panic!("unexpected {other}"),
                        },
                        || {
                            let qb = Qb::connect(1).unwrap();
                            if !failed {
                                tick(&app, &qb, &[]).unwrap();
                                let mut st = app.read();
                                assert!(st["jobs"][tag]["_watch"].is_object());
                                st["jobs"][tag]["_watch"]["since"] = json!(now() - 901);
                                let mut inconsistent = st.clone();
                                inconsistent["jobs"][tag]["_episodes"] = json!([2, 3]);
                                app.commit(&inconsistent).unwrap();
                                tick(&app, &qb, &[]).unwrap();
                                assert!(app.read()["jobs"][tag]["_swap"].is_null());
                                app.commit(&st).unwrap();
                            }
                            tick(&app, &qb, &[]).unwrap();
                            let st = app.read();
                            if recover {
                                assert!(st["jobs"][tag]["_replaced"].is_null());
                                assert!(st["jobs"][tag]["_swap"].is_null());
                                return;
                            }
                            let next = &st["jobs"][s(&st["jobs"][tag]["_replaced"])];
                            assert_eq!(st["jobs"][tag]["state"], "取消");
                            assert_eq!(st["history"]["s"]["1"]["path"], "first.mkv");
                            assert_eq!(next["n"], 2);
                            assert_eq!(next["size"], 1048576);
                            assert_eq!(
                                next["_wanted"],
                                json!([["Season/12.3.Some.Name.S02EP02.mp4", 1048576]])
                            );
                            assert!(next["_xl"].is_null());
                            assert_eq!(next["_switches"], if same { 0 } else { 1 });
                            assert_eq!(next["_expected"] == HASH, same);
                        },
                    );
                },
            );
        });
    }
}

#[test]
fn manual_switch_requires_an_eligible_stalled_job_and_cancels_on_progress() {
    mounted(|app, _| {
        let mut st = initial(&app);
        let request = || app.command("switchSource", &json!({"tag":"old"}));
        app.commit(&st).unwrap();
        assert!(request().is_err());
        merge(
            &mut st["jobs"]["old"],
            json!({"state":"downloading","speed":0,"_xl":{}}),
        );
        app.commit(&st).unwrap();
        assert!(request().is_ok());
        let mut st = app.read();
        assert!(st["jobs"]["old"]["_switchRequested"].is_number());
        st["jobs"]["old"]["speed"] = json!(300);
        app.commit(&st).unwrap();
        tick(&app, &Qb::connect(1).unwrap(), &[]).unwrap();
        assert!(app.read()["jobs"]["old"]["_switchRequested"].is_null());
        assert!(request().is_err());
    });
}

#[test]
fn rechecks_manual_requests_and_forgets_observations_on_disconnect() {
    mounted(|app, _| {
        let mut st = initial(&app);
        merge(
            &mut st["jobs"]["old"],
            json!({"state":"downloading","speed":0}),
        );
        for patch in [
            json!({"tag":"different"}),
            json!({"_manual":true}),
            json!({"_switches":2}),
            json!({"_swap":{}}),
        ] {
            let mut bad = st.clone();
            merge(&mut bad["jobs"]["old"], patch);
            assert!(super::request(&mut bad, "old").is_err());
        }
        super::request(&mut st, "old").unwrap();
        let qb = Qb::connect(1).unwrap();
        app.commit(&st).unwrap();
        with_http(
            |_| reply(json!({"connection_status":"connected"})),
            || tick(&app, &qb, &[old("stalledDL")]).unwrap(),
        );
        let mut st = app.read();
        assert!(st["jobs"]["old"]["_watch"].is_object());
        st["jobs"]["old"]["_xl"] = json!({});
        app.commit(&st).unwrap();
        tick(&app, &qb, &[]).unwrap();
        assert!(app.read()["jobs"]["old"]["_watch"].is_null());
        tick(&app, &qb, &[]).unwrap();
        assert!(app.read()["jobs"]["old"]["_watch"].is_null());
        st["jobs"]["old"]["speed"] = json!(200);
        app.commit(&st).unwrap();
        tick(&app, &qb, &[]).unwrap();
        assert!(app.read()["jobs"]["old"]["_watch"].is_null());
    });
}

#[test]
fn restores_the_bound_xunlei_task_and_cancels_a_standby_before_manual_control() {
    mounted(|app, _| {
        let tag = "af-0123456789abcdef0123456789abcdef";
        let mut st = initial(&app);
        let j = json!({"tag":tag,"kind":"movie","url":format!("magnet:?xt=urn:btih:{HASH}"),"hash":HASH,"_xl":{"digest":HASH,"id":"task","dest":"d"},"_swap":{"next":{"tag":"new","_expected":SECOND}}});
        st["jobs"] = json!({tag:j});
        with_env(&[("XUNLEI_API_KEY", "key")], || {
            with_http(
                move |r| match r.url().path() {
                    "/api/v2/torrents/info" => reply(json!([])),
                    "/v1/tasks/task" => reply(
                        json!({"id":"task","url":format!("magnet:?xt=urn:btih:{HASH}"),"destination_id":"d","status":"paused"}),
                    ),
                    "/v1/tasks/task/resume" | "/v1/tasks/task/pause" => {
                        reply(json!({"operation":{"status":"confirmed"}}))
                    }
                    other => panic!("{other}"),
                },
                || {
                    super::control(&Qb::connect(1).unwrap(), &j, &Value::Null, "start").unwrap();
                    crate::downloads::control(&mut st, "stop", tag).unwrap();
                    assert_eq!(st["jobs"]["new"]["state"], "取消");
                    assert_eq!(st["jobs"][tag]["_manual"], true);
                },
            );
        });
    });
}

#[test]
fn load_limited_submissions_reuse_finished_slots_without_replaying_unknown_adds() {
    with_env(&[("DOWNLOAD_CONCURRENCY", "2")], || {
        let mut st = json!({
            "shows":{"s":{"kind":"anime"}},
            "jobs":{
                "first":{"key":"s","at":now(),"state":"完成"},
                "second":{"key":"s","at":now(),"state":"提交中"}
            }
        });
        assert!(super::slots(&st, &[], true));
        let mut tagged = old("queuedDL");
        tagged["tags"] = json!("second");
        assert!(super::slots(&st, &[tagged, old("pausedDL")], true));
        assert!(!super::slots(&st, &[old("queuedDL")], true));
        st["jobs"]["second"]["_manual"] = json!(true);
        assert!(super::slots(&st, &[old("downloading")], true));
        assert_eq!(super::quality_budget(&st), usize::MAX);
        st["jobs"]["second"]["_manual"] = json!(false);
        assert!(!super::slots(&st, &[old("downloading")], true));
        assert_eq!(super::quality_budget(&st), 1);
        st["jobs"]["first"]["state"] = json!("等待下载器确认");
        assert!(!super::slots(&st, &[], true));
        assert!(super::slots(&st, &[], false));
        st["jobs"]["first"]["_xl"] = json!({});
        assert!(super::slots(&st, &[], false));
        st["jobs"]["second"]["_xl"] = json!({});
        assert!(!super::slots(&st, &[], false));
    });
}
