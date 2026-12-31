use super::{job, release, run, service, task, video, with_media, with_provider, xunlei_upgrade};
use crate::{
    downloads::XUNLEI_SLOTS,
    merge, now, num,
    quality::{advance_error, command, execute, failover, record},
    s,
    support::{reply, with_env, with_http},
};
use serde_json::{Value, json};
use std::fs;
use tempfile::TempDir;

#[test]
fn transfer_poll_respects_pauses_month_rollover_deadlines_and_parked_receipts() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir);
    let mut poll = json!({"op":"plan","transfers":true});
    assert_eq!(execute(&app, &poll).unwrap(), json!({}));
    let mut st = app.read();
    assert_eq!(command(&app, &mut st, &poll).unwrap(), json!({}));
    st["live"] = json!(true);
    app.commit(&st).unwrap();
    assert_eq!(execute(&app, &poll).unwrap(), json!({}));
    poll["month"] = json!("2026-12");
    assert_eq!(execute(&app, &poll).unwrap(), json!({"due":true}));
    st["_quality"] = json!({"month":"2026-12","later":{"next":true},"manual":{"next":"Next"}});
    app.commit(&st).unwrap();
    assert_eq!(execute(&app, &poll).unwrap(), json!({}));
    st = app.read();
    assert!(st["_quality"]["failures"].is_array());

    app.quality_ready
        .lock()
        .unwrap()
        .insert("next".to_owned(), vec![json!({"until":now()+120})]);
    for receipt in [
        json!({"_watch":{"since":now()-100,"window":45}}),
        json!({"_parkedUntil":now()-10}),
    ] {
        st["_upgrades"]["k"] = receipt;
        app.commit(&st).unwrap();
        assert_eq!(execute(&app, &poll).unwrap()["itemId"], "k");
    }
    st["_upgrades"]["k"] = json!({});
    app.commit(&st).unwrap();
    assert_eq!(execute(&app, &poll).unwrap()["itemId"], "next");
}

#[test]
fn reviews_ignore_stale_deferrals_and_requeue_retryable_failures_without_history() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir);
    let mut st = json!({"live":true,"_quality":{"failures":[{"movieId":"other"},{"movieId":"k","state":"下载停滞"}],"later":{"k":true}}});
    let original = st.clone();
    command(
        &app,
        &mut st,
        &json!({"op":"defer","itemId":"k","review":true,"busy":true}),
    )
    .unwrap();
    assert_eq!(st, original);
    run(
        &app,
        &mut st,
        &json!({"itemId":"k","title":"Demo"}),
        "upgrade",
        "",
    )
    .unwrap();
    assert_eq!(st["_quality"]["manual"]["k"], "Demo");
    assert!(st["_quality"]["later"]["k"].is_null());
    assert!(st["_quality"]["rejected"].is_null());
}

#[test]
fn manual_recheck_keeps_a_partial_as_standby_or_wakes_the_existing_receipt() {
    with_media(|app, _, item| {
        for progress in [0.3, 0.9] {
            let mut st = app.read();
            st["live"] = json!(true);
            let mut j = job(&item);
            merge(
                &mut j,
                json!({"_parkedUntil":now()+7200,"progress":progress,"_expected":"a".repeat(40)}),
            );
            st["_upgrades"]["k"] = j;
            run(app, &mut st, &item, "upgrade", "").unwrap();
            if progress < 0.8 {
                assert!(st["_upgrades"]["k"].is_null());
                assert_eq!(st["_quality"]["standby"]["k"]["progress"], progress);
            } else {
                assert!(num(&st["_upgrades"]["k"]["_parkedUntil"]) <= now());
                assert_eq!(st["_upgrades"]["k"]["progress"], progress);
                assert!(num(&st["_quality"]["retry"]["k"]) <= now());
            }
        }
    });
}

#[test]
fn recently_stalled_hash_defers_the_automatic_search_without_losing_the_review() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        st["_quality"]["manual"]["k"] = json!("Demo");
        st["_quality"]["rejected"]["other"]["attempts"]["a".repeat(40)] =
            json!({"reason":"下载停滞","at":now()-30});
        let result = with_provider(json!([release(4_000_000)]), json!([]), || {
            run(app, &mut st, &item, "advance", "").unwrap()
        });
        assert_eq!(result["waiting"], true, "{result}");
        assert_eq!(st["_quality"]["explanation"]["k"], failover::COOLING);
        assert_eq!(st["_quality"]["manual"]["k"], "Demo");
        assert!(st["_upgrades"]["k"].is_null());
    });
}

#[test]
fn parked_status_is_local_and_resume_requires_time_capacity_and_a_matching_receipt() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        st["_upgrades"]["k"] = job(&item);
        st["_upgrades"]["k"]["_parkedUntil"] = json!(now() + 3600);
        let status = run(app, &mut st, &item, "status", "").unwrap();
        assert_eq!(status["job"]["state"], "已暂停，保留进度");
        with_provider(json!([]), json!([]), || {
            run(app, &mut st, &item, "advance", "").unwrap();
            assert_eq!(st["_upgrades"]["k"]["state"], "已暂停，保留进度");
            st["_upgrades"]["k"]["_parkedUntil"] = json!(now() - 10);
            st["_upgrades"]["busy"] = json!({});
            with_env(&[("MYMEDIA_QUALITY_DOWNLOADS", "1")], || {
                run(app, &mut st, &item, "advance", "").unwrap();
                assert_eq!(st["_upgrades"]["k"]["state"], "已暂停，保留进度");
                let request = json!({"op":"download","_movie":item});
                let mut full = app.read();
                full["live"] = json!(true);
                full["_upgrades"]["busy"] = json!({});
                assert_eq!(
                    command(app, &mut full, &request).unwrap_err(),
                    "画质下载位已满，请稍后重试"
                );
            });
            let result = run(app, &mut st, &item, "advance", "").unwrap();
            assert_eq!(result["reason"], "下载失败，暂停任务已不在下载器");
            assert!(st["_upgrades"]["k"].is_null());
        });
    });
}

#[test]
fn xunlei_resume_checks_capacity_and_reconciles_a_lost_response() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        st["_upgrades"]["k"] = xunlei_upgrade(&item);
        st["_upgrades"]["k"]["_parkedUntil"] = json!(now() - 1);
        st["_upgrades"]["k"]["transferDetail"] = json!("暂停");
        for id in 0..XUNLEI_SLOTS {
            st["jobs"][id.to_string()] = json!({"_xl":{},"state":"下载中"});
        }
        let url = st["_upgrades"]["k"]["url"].clone();
        let mut status = "paused";
        with_env(&[("XUNLEI_API_KEY", "test")], || {
            with_http(
                move |req| match req.url().path() {
                    "/v1/tasks/t" => reply(
                        json!({"id":"t","destination_id":"dir","url":url,"status":status,"progress":30,"speed_bytes_per_second":102400}),
                    ),
                    "/v1/tasks/t/resume" => {
                        status = "running";
                        Err("lost response")
                    }
                    path => panic!("{path}"),
                },
                || {
                    run(app, &mut st, &item, "advance", "").unwrap();
                    assert!(st["_upgrades"]["k"]["_parkedUntil"].is_number());
                    assert!(num(&st["_quality"]["retry"]["k"]) >= now() + 55);
                    st["jobs"] = json!({});
                    run(app, &mut st, &item, "advance", "").unwrap();
                    assert_eq!(st["_upgrades"]["k"]["_resuming"], true);
                    assert_eq!(app.read()["_upgrades"]["k"]["_resuming"], true);
                    assert!(num(&st["_quality"]["retry"]["k"]) >= now() + 55);
                    run(app, &mut st, &item, "advance", "").unwrap();
                    assert_eq!(st["_upgrades"]["k"]["state"], "下载中");
                    assert!(st["_upgrades"]["k"]["_resuming"].is_null());
                    assert!(st["_upgrades"]["k"]["transferDetail"].is_null());
                },
            )
        });
    });
}

#[test]
fn copied_rollback_records_the_saved_inode_but_rebinds_history_from_the_original() {
    let before = json!([1, 2, 3, 4]);
    let saved = json!([1, 3, 3, 5]);
    let after = json!([1, 4, 6, 7]);
    let mut st = json!({"history":{"series":{"a":{"device":1,"identity":[2,3,4]}}}});
    record(&mut st, "k", &before, after.clone(), "tag", Some(&saved));
    assert_eq!(st["_revisions"]["k"][0]["original"], saved);
    assert_eq!(st["_revisions"]["k"][0]["current"], after);
    assert_eq!(st["history"]["series"]["a"]["identity"], json!([4, 6, 7]));
}

#[test]
fn admission_errors_preserve_an_existing_receipt_instead_of_queueing_a_second_transfer() {
    for reason in [failover::COOLING, crate::downloads::IN_FLIGHT] {
        let mut st = json!({"_upgrades":{"k":{"tag":"existing","state":"下载中"}}});
        assert_eq!(advance_error(&mut st, "k", reason, true)["waiting"], true);
        assert_eq!(st["_upgrades"]["k"]["tag"], "existing");
        assert_eq!(st["_upgrades"]["k"]["verificationRetries"], 1);
        assert!(st["_quality"]["later"]["k"].is_null());
    }
}

#[test]
fn cancel_only_removes_the_selected_review_from_the_recheck_queue() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["_quality"]["recheck"] = json!(["first", "k", "last"]);
        st["_upgrades"]["k"] = job(&item);
        with_provider(json!([]), json!([]), || {
            run(app, &mut st, &item, "cancel", "upgrade-1").unwrap();
        });
        assert_eq!(st["_quality"]["recheck"], json!(["first", "last"]));
    });
}

#[test]
fn previously_parked_downloads_only_time_out_at_zero_progress() {
    with_media(|app, _, item| {
        for progress in [0.4, 0.] {
            let mut st = app.read();
            st["live"] = json!(true);
            let mut j = job(&item);
            merge(
                &mut j,
                json!({"_parks":1,"_expected":"a".repeat(40),"at":now()-86500,
                "version":{"title":"Demo","size":1,"height":72}}),
            );
            st["_upgrades"]["k"] = j;
            let mut t = task("upgrade-1", "downloading");
            t["progress"] = json!(progress);
            let out = with_provider(json!([]), json!([t]), || {
                run(app, &mut st, &item, "advance", "").unwrap()
            });
            if progress == 0. {
                assert!(s(&out["reason"]).starts_with("下载超时"), "{out}");
            } else {
                assert_eq!(st["_upgrades"]["k"]["progress"], progress);
            }
        }
    });
}

#[test]
fn delayed_or_offline_start_acknowledgements_schedule_a_fast_poll_without_stall_evidence() {
    with_media(|app, _, item| {
        for mode in ["offline", "missing", "disconnected", "disabled"] {
            let mut st = app.read();
            st["live"] = json!(true);
            st["_upgrades"]["k"] = job(&item);
            st["_upgrades"]["k"]["_selectFeature"] = json!({"kind":"movie"});
            let mut t = task("upgrade-1", "stoppedDL");
            merge(&mut t, json!({"dlspeed":0,"progress":0.,"downloaded":0}));
            let mut started = false;
            let stall = if mode == "disabled" { "0" } else { "900" };
            with_env(&[("QB_STALL_SECONDS", stall)], || {
                with_http(
                    move |req| match req.url().path() {
                        "/api/v2/torrents/info" if started && mode == "offline" => Err("offline"),
                        "/api/v2/torrents/info" if started && mode == "missing" => reply(json!([])),
                        "/api/v2/torrents/info" => reply(json!([t])),
                        "/api/v2/torrents/files" => reply(
                            json!([{"name":"Demo.2020.mkv","index":5,"priority":1,"size":100}]),
                        ),
                        "/api/v2/torrents/start" => {
                            started = true;
                            t["state"] = json!("stalledDL");
                            reply(json!({}))
                        }
                        "/api/v2/transfer/info" => reply(
                            json!({"connection_status":if mode=="disconnected" {"disconnected"} else {"connected"}}),
                        ),
                        other => panic!("{other}"),
                    },
                    || run(app, &mut st, &item, "advance", "").unwrap(),
                )
            });
            assert!(st["_upgrades"]["k"]["_watch"].is_null(), "{mode}");
            assert!(st["_upgrades"]["k"]["_selectFeature"].is_null());
            assert!(
                (now() - 2..=now() + 3).contains(&num(&st["_quality"]["retry"]["k"])),
                "{mode}"
            );
        }
    });
}

#[test]
fn linked_download_preserves_coordinates_and_only_replaces_a_matching_standby() {
    with_media(|app, root, mut item| {
        fs::hard_link(root.join("movie/Demo.mkv"), root.join("anime/Demo.mkv")).unwrap();
        merge(
            &mut item,
            json!({"kind":"anime","season":"2","episode":"22","qualityNumber":10,"qualitySeason":1,"qualityBgm":363569,"qualityLocal":true}),
        );
        let mut st = app.read();
        st["live"] = json!(true);
        let hash = "a".repeat(40);
        app.choices.lock().unwrap()["linked"] = json!({"movie":item,"linked":true,"season":1,"episode":10,"until":now()+600,"version":{"title":"Demo - 10"},"url":format!("magnet:?xt=urn:btih:{hash}")});
        let request = json!({"_movie":item,"op":"download","choice":"linked"});
        let mut standby = job(&item);
        merge(
            &mut standby,
            json!({"_expected":"b".repeat(40),"transferDetail":"断点已保留"}),
        );
        for field in ["original", "ref"] {
            st["_quality"]["standby"]["k"] = standby.clone();
            st["_quality"]["standby"]["k"][field] = Value::Null;
            assert_eq!(
                command(app, &mut st, &request).unwrap_err(),
                "原电影已改变，请取消本次升级"
            );
        }
        st["_quality"]["standby"]["k"] = standby;
        with_provider(json!([]), json!([]), || {
            command(app, &mut st, &request).unwrap()
        });
        let j = &st["_upgrades"]["k"];
        assert_eq!(j["previousTransfer"], "断点已保留");
        assert_eq!(j["_linkedTarget"], json!([10, 1, "2", true, 1]));
        assert_eq!(j["_linkedBgm"], 363569);
        assert_eq!(j["kind"], "anime");
        assert_eq!(j["n"], 10);
        assert_eq!(j["number"], 22);
    });
}

#[test]
fn linked_inspection_validates_bangumi_legacy_and_local_episode_coordinates() {
    with_media(|app, root, mut item| {
        fs::hard_link(root.join("movie/Demo.mkv"), root.join("anime/Demo.mkv")).unwrap();
        merge(
            &mut item,
            json!({"kind":"anime","season":"2","episode":"22","qualityNumber":10,"qualityBgm":363569}),
        );
        let stage = root.join("stage/upgrade-1");
        fs::create_dir(&stage).unwrap();
        let clip = root.join("new.mkv");
        video(&clip, "256x144");
        let mut st = app.read();
        with_provider(json!([]), json!([task("upgrade-1", "stalledUP")]), || {
            for (episode, mapped_season, local, link, season) in [
                (10, 0, false, Value::Null, 2),
                (10, 1, false, json!([10, 1, "2", false, 1]), 1),
                (10, 0, false, json!([10, 0, "2", false, 2]), 2),
                (22, 1, true, json!([10, 1, "2", true, 2]), 2),
            ] {
                item["qualitySeason"] = json!(mapped_season);
                item["qualityLocal"] = json!(local);
                let mut j = job(&item);
                merge(
                    &mut j,
                    json!({"n":episode,"number":22,"_linkedBgm":363569,"_linkedTarget":link}),
                );
                st["_upgrades"]["k"] = j;
                let file = stage.join(format!("Demo.S{season:02}E{episode:02}.mkv"));
                fs::hard_link(&clip, &file).unwrap();
                let result = run(app, &mut st, &item, "inspect", "upgrade-1").unwrap();
                assert_eq!(result["actual"]["height"], 144);
                fs::remove_file(file).unwrap();
            }
            for (episode, local, link, bgm, number) in [
                (10, true, Value::Null, 1, 22),
                (10, true, Value::Null, 363569, 23),
                (11, true, Value::Null, 363569, 22),
                (10, true, json!([10, 1, "2", true, 2]), 363569, 22),
                (22, false, json!([10, 1, "2", false, 2]), 363569, 22),
                (23, true, json!([10, 1, "2", true, 2]), 363569, 22),
            ] {
                item["qualityLocal"] = json!(local);
                let mut j = job(&item);
                merge(
                    &mut j,
                    json!({"n":episode,"number":number,"_linkedBgm":bgm,"_linkedTarget":link}),
                );
                st["_upgrades"]["k"] = j;
                let result = run(app, &mut st, &item, "inspect", "upgrade-1").unwrap();
                assert!(
                    s(&result["reason"]).contains("番剧分集映射已变更"),
                    "{result}"
                );
                assert!(st["_upgrades"]["k"].is_null());
            }
        });
    });
}
