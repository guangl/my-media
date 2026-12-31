use super::super::{
    best_version, candidates, checked_sources, collect_choices, deadline_due, due_job, explain,
    failover, improves, linked_anime, linked_target, public, public_feed, safe, scheduled,
    selection_due, snapshot, target, transaction::Work, transfer, versions, waiting, waiting_label,
};
use super::{release, service, with_media, with_provider};
use crate::{
    Acquisition,
    downloads::tests::raw,
    now, num, rows,
    support::{reply, with_env, with_http},
};
use axum::http::Response;
use serde_json::{Value, json};
use std::{collections::HashSet, fs};
use tempfile::TempDir;

#[test]
fn recheck_counts_existing_and_parked_jobs_once_and_ignores_blank_keys() {
    let st = json!({
        "_quality":{"month":"2026-12","manual":{"c":"C"},"later":{"a":true,"b":true,"c":true},
            "recheck":["","a","b","c","d"]},
        "_upgrades":{"b":{"movieId":"b","_parkedUntil":10},"d":{"movieId":"d"}}
    });
    let mut out = json!({});
    snapshot(&st, &mut out);
    assert_eq!(out["qualityScan"]["recheckPending"], 4);
    assert_eq!(rows(&out["upgrades"]).len(), 4);
    assert_eq!(waiting(&st), ["a", "c"]);
    assert_eq!(
        public(&json!({"_xl":{},"_stopping":true,"state":"下载中"}))["state"],
        "下载中"
    );
    let parked = json!({"_selectFeature":{},"_parkedUntil":10});
    assert!(!selection_due(&parked, &json!(0)));
    assert!(!selection_due(
        &json!({"_selectFeature":{},"_manual":true}),
        &json!(0)
    ));
    assert!(!deadline_due(&json!({"_watch":{"since":1,"window":0}}), 10));
    let jobs = json!({"a":parked});
    assert_eq!(due_job(&jobs, &Value::Null, 0, 10), None);
    assert_eq!(due_job(&jobs, &Value::Null, 1, 9), None);
    assert_eq!(due_job(&jobs, &Value::Null, 1, 10), Some("a"));
}

#[test]
fn verified_longer_edits_still_require_compatible_depth_and_bitrate() {
    let old = json!({"duration":100,"height":720,"depth":"10 bit","bitrate":100});
    let mut new = json!({"duration":120,"height":1080,"depth":"10 bit","bitrate":120});
    let verify = |v: &Value| safe(&old, v, &Value::Null, true);
    assert_eq!(verify(&new), Err("时长差异过大，已保留原版"));
    new["_verifiedExtension"] = json!(true);
    verify(&new).unwrap();
    assert_eq!(best_version(std::slice::from_ref(&new), &old), Some(&new));
    new["depth"] = json!("8 bit");
    assert_eq!(verify(&new), Err("视频位深降低，保留原版"));
    assert!(best_version(std::slice::from_ref(&new), &old).is_none());
    new["duration"] = json!(80);
    assert_eq!(verify(&new), Err("时长差异过大，已保留原版"));
    assert!(!improves(&old, &old, &Value::Null, "size"));
    assert!(!improves(
        &old,
        &json!({"height":360}),
        &Value::Null,
        "bitrate"
    ));
    assert!(!improves(
        &old,
        &json!({"height":720,"bitrate":1}),
        &Value::Null,
        "bitrate"
    ));
}

#[test]
fn rejection_summary_preserves_distinct_evidence_in_rank_order() {
    let old = json!({"height":720,"audio":"FLAC","color":"HDR PQ","depth":"10 bit","codec":"AVC"});
    let options = [
        json!({"seeders":0}),
        json!({"seeders":0}),
        json!({}),
        json!({"height":480}),
        json!({"height":720,"audio":"AAC"}),
        json!({"height":720,"audio":"FLAC","color":"SDR"}),
        json!({"height":720,"depth":"8 bit"}),
        json!({"height":720}),
        json!({"height":720,"size":100}),
        json!({"height":720,"size":100,"codec":"H264"}),
    ];
    let detail = explain(&options, &old, 10, 0, 0);
    assert_eq!(
        detail,
        "匹配 10 个版本，无做种、缺少分辨率、分辨率偏低、无损音轨可能降级、动态范围降低、视频位深降低、缺少单集大小、转码收益不明确、预估码率提升不足"
    );
    assert_eq!(
        checked_sources(&options, vec![], detail.clone()),
        (vec![], detail)
    );
    assert_eq!(
        explain(&options[7..8], &Value::Null, 1, 0, 0),
        "匹配 1 个版本，缺少单集大小"
    );
    assert_eq!(explain(&[], &old, 2, 0, 2), "2 个合集无法唯一定位本集");
    assert_eq!(explain(&[], &old, 2, 0, 0), "检索到 2 条，未匹配到本集正片");
}

#[test]
fn mapped_episodes_validate_boundaries_and_title_coordinates() {
    let mut item = json!({"kind":"anime","title":"Demo","ref":"tmdb:123","qualityBgm":23,"qualityNumber":10000,"season":"2","episode":"22"});
    assert!(linked_anime(&item).is_none());
    item["qualityNumber"] = json!(10);
    item["season"] = json!("0");
    assert!(linked_anime(&item).is_none());
    item["season"] = json!("2");
    item["qualitySeason"] = json!(2);
    assert_eq!(linked_anime(&item).unwrap()["_qualitySplit"], false);
    item["qualitySeason"] = json!(1);
    assert_eq!(linked_anime(&item).unwrap()["_qualitySplit"], true);
    assert_eq!(
        linked_target(&item, &json!({"ep":10,"title":"Demo S01E11"})),
        None
    );
    assert_eq!(
        linked_target(&item, &json!({"ep":10,"title":"Demo S01E10"})),
        Some((1, 10))
    );
    assert_eq!(
        linked_target(&item, &json!({"episodeRange":"1-12","title":"Demo S01E01"})),
        Some((1, 10))
    );
}

const DISCOVERY: &[(&str, &str)] = &[
    ("MYMEDIA_DISCOVERY_URL", "http://127.0.0.1:8879"),
    ("MYMEDIA_DISCOVERY_TOKEN", "fixture"),
];

fn discovery<T>(response: Value, action: impl FnOnce() -> T) -> T {
    with_env(DISCOVERY, || {
        with_http(
            move |_| reply(json!({"resultJson":response.to_string()})),
            action,
        )
    })
}

#[test]
fn cache_limits_subjects_and_retries_expired_empty_oversized_or_partial_results() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir);
    let feed = |id| public_feed(&app, &json!({"bgm":id}));
    discovery(json!([[{"ep":1}],[]]), || {
        for id in 0..=8 {
            assert_eq!(feed(id).0[0]["ep"], 1);
        }
    });
    assert_eq!(app.quality_feeds.lock().unwrap().len(), 8);
    with_http(
        |_| panic!("fresh feed must be reused"),
        || assert_eq!(feed(8).0[0]["ep"], 1),
    );
    let slot = app.quality_feeds.lock().unwrap()[&8].clone();
    slot.lock().unwrap().as_mut().unwrap().0 = now() - 1;
    discovery(json!([[{"ep":2}],[]]), || assert_eq!(feed(8).0[0]["ep"], 2));
    discovery(json!([[], []]), || assert!(feed(9).0.is_empty()));
    assert!(!app.quality_feeds.lock().unwrap().contains_key(&1));
    discovery(json!([[{"ep":3}],["offline"]]), || {
        assert_eq!(feed(9).1, ["offline"])
    });
    discovery(json!([vec![json!({}); 1501], []]), || {
        assert_eq!(feed(9).0.len(), 1501)
    });
    assert!(
        app.quality_feeds.lock().unwrap()[&9]
            .lock()
            .unwrap()
            .is_none()
    );
}

#[test]
fn manifest_errors_are_attributed_to_the_index() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir);
    with_env(DISCOVERY, || {
        for message in ["合集清单格式无效", "来源请求超时", "无法解析来源"] {
            with_http(
                move |_| {
                    Ok(Response::builder()
                        .status(400)
                        .body(json!({"message":message}).to_string())
                        .unwrap()
                        .into())
                },
                || {
                    let (_, errors) = candidates(
                        &app,
                        &Value::Null,
                        &Value::Null,
                        &mut json!({"kind":"series"}),
                        1,
                    );
                    assert_eq!(errors, [format!("iTorrents · {message}")]);
                },
            );
        }
    });
}

fn magnet(id: &str) -> String {
    format!("magnet:?xt=urn:btih:{}", id.repeat(40))
}

#[test]
fn candidates_recheck_episode_files_and_suppress_aliases_and_standbys() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir);
    let st = json!({"_quality":{"standby":{"k":{"_expected":"a".repeat(40)}}}});
    let item = json!({"itemId":"k","episode":"2"});
    let get = |kind: &str| {
        versions(
            &app,
            &st,
            &item,
            json!({"kind":kind,"season":1}),
            &Value::Null,
            &Value::Null,
            true,
        )
    };
    let series = discovery(
        json!([[
        {"episodeFile":{"season":1,"episode":1}},
        {"episodeFile":{"season":2,"episode":2}},
        {"episodeFile":{"season":1,"episode":2},"url":magnet("a")},
        {"episodeFile":{"season":1,"episode":2},"url":magnet("b"),"matchName":"Demo"},
        {"episodeFile":{"season":1,"episode":2},"url":magnet("b")},
        {"episodeFile":{"season":1,"episode":2}}
    ],null]),
        || get("series"),
    );
    assert_eq!(
        (series.found, series.excluded, series.records.len()),
        (6, 1, 2)
    );
    assert_eq!(series.records[0].1["english"], "Demo");
    let anime = discovery(
        json!([[
        {"episodeRange":"1-1"},{"episodeRange":"bad"},{"episodeRange":"1-a"},
        {"episodeRange":"1-3"},{"ep":3},{"ep":2,"title":"Demo S02E02"},{"ep":2,"title":"Demo S01E02"}
    ],[]]),
        || get("anime"),
    );
    assert_eq!((anime.unresolved, anime.options.len()), (3, 1));
}

#[test]
fn shortlist_skips_missing_records_deduplicates_torrents_and_limits_attempts() {
    let mut options = vec![];
    let mut records = vec![];
    for (n, id) in ["a", "b", "c", "d", "d", "e", "f"].iter().enumerate() {
        let key = n.to_string();
        options.push(json!({"choice":key,"height":1080,"seeders":n+1}));
        if *id != "f" {
            records.push((key, json!({"url":magnet(id)})));
        }
    }
    let (choices, retry) = collect_choices(&mut options, &records, &json!({"height":720}));
    assert_eq!(retry, i64::MAX);
    assert_eq!(
        choices,
        ["e", "d", "c", "b"].map(|id| json!({"url":magnet(id)}))
    );
}

fn pending() -> Value {
    json!({"live":true,"_quality":{"manual":{"k":"Demo"}}})
}

#[test]
fn scheduled_reviews_require_live_unoccupied_keys_and_elapsed_cooldowns() {
    let mut st = pending();
    assert!(scheduled(&st, "k"));
    assert!(!scheduled(&st, ""));
    assert!(!scheduled(&st, "absent"));
    st["_upgrades"]["k"] = json!({});
    assert!(!scheduled(&st, "k"));
    st["_upgrades"] = json!({});
    st["_quality"]["retry"]["k"] = json!(now() + 300);
    assert!(!scheduled(&st, "k"));
    st["live"] = json!(false);
    assert!(!scheduled(&st, "k"));
    assert_eq!(
        waiting_label(
            &json!({"explanation":{"k":failover::COOLING},"retry":{"k":1}}),
            "k"
        ),
        "等待下载位"
    );
}

#[test]
fn full_queue_allows_one_standby_review_only_when_idle() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir);
    let idle = HashSet::new();
    let mut st = json!({"live":true,"_quality":{"remaining":["","k"]}});
    app.commit(&st).unwrap();
    assert_eq!(app.quality_checks(&idle, 1, 0), ["k"]);
    with_env(&[("MYMEDIA_QUALITY_DOWNLOADS", "1")], || {
        st["_upgrades"]["active"] = json!({});
        app.commit(&st).unwrap();
        assert_eq!(app.quality_checks(&idle, 1, 0), ["k"]);
        st["_quality"]["later"]["k"] = json!(true);
        app.commit(&st).unwrap();
        assert!(
            app.quality_checks(&HashSet::from(["other".into()]), 1, 0)
                .is_empty()
        );
        assert_eq!(app.quality_checks(&idle, 1, 0), ["k"]);
        app.quality_ready
            .lock()
            .unwrap()
            .insert("k".into(), vec![json!({"until":now()+300})]);
        assert!(app.quality_checks(&idle, 1, 0).is_empty());
        st["_quality"]["remaining"] = json!([]);
        app.commit(&st).unwrap();
        assert!(app.quality_checks(&idle, 1, 0).is_empty());
    });
}

#[test]
fn preview_shutdown_legacy_and_unscheduled_rows_never_start_a_review() {
    let dir = TempDir::new().unwrap();
    let mut app = service(&dir);
    let st = pending();
    app.commit(&st).unwrap();
    let item = json!({"itemId":"k"});
    app.check_quality(&json!({"itemId":"missing"})).unwrap();
    app.check_quality(&json!({"itemId":"k","kind":"av"}))
        .unwrap();
    std::sync::Arc::get_mut(&mut app).unwrap().preview = true;
    app.check_quality(&item).unwrap();
    assert!(app.quality_checks(&HashSet::new(), 1, 0).is_empty());
    std::sync::Arc::get_mut(&mut app).unwrap().preview = false;
    app.shutdown();
    app.check_quality(&item).unwrap();
    assert!(app.quality_checks(&HashSet::new(), 1, 0).is_empty());
    assert_eq!(app.read(), st);
}

#[test]
fn changed_standby_or_switch_bindings_end_the_review_before_network_access() {
    with_media(|app, _, item| {
        let prior = target(&item).unwrap().1;
        for field in ["standby", "switch"] {
            for binding in [
                json!({"original":[]}),
                json!({"original":prior,"ref":"tmdb:2"}),
                json!({"original":prior,"ref":item["ref"]}),
            ] {
                let mut st = pending();
                st["_quality"][field]["k"] = json!({});
                let matched = binding["ref"] == item["ref"];
                st["_quality"][if field == "switch" {
                    "rejected"
                } else {
                    "standby"
                }]["k"] = binding;
                app.commit(&st).unwrap();
                with_provider(json!([release(4000)]), json!([]), || {
                    app.check_quality(&item).unwrap()
                });
                let q = &app.read()["_quality"];
                if matched {
                    assert_eq!(q["later"]["k"], true);
                } else {
                    assert_eq!(q["recent"][0]["state"], "原文件已变动，停止换源");
                }
            }
        }
        app.commit(&pending()).unwrap();
        app.check_quality(&json!({"itemId":"k"})).unwrap();
        assert_eq!(app.read()["_quality"]["recent"][0]["state"], "资源检查失败");
    });
}

#[test]
fn concurrent_queue_revision_or_shutdown_cannot_publish_obsolete_offers() {
    with_media(|app, _, item| {
        for field in ["month", "manual", "_revisions", "shutdown"] {
            app.commit(&pending()).unwrap();
            let writer = app.clone();
            with_http(
                move |_| {
                    let mut next = writer.read();
                    match field {
                        "month" => next["_quality"]["month"] = json!("2027-01"),
                        "manual" => next["_quality"]["manual"]["k"] = json!("Renamed"),
                        "_revisions" => next["_revisions"]["k"] = json!([{"tag":"updated"}]),
                        _ => writer.shutdown(),
                    }
                    writer.commit(&next).unwrap();
                    reply(json!({"torrents":[release(4000)]}))
                },
                || app.check_quality(&item).unwrap(),
            );
            assert!(app.read()["_quality"]["later"]["k"].is_null(), "{field}");
            assert!(app.quality_ready.lock().unwrap().is_empty());
        }
    });
}

#[test]
fn rename_while_searching_retries_without_queuing_stale_results() {
    with_media(|app, root, item| {
        app.commit(&pending()).unwrap();
        let path = root.join("movie/Demo.mkv");
        with_http(
            move |_| {
                fs::rename(&path, path.with_extension("moved")).unwrap();
                reply(json!({"torrents":[release(4000)]}))
            },
            || app.check_quality(&item).unwrap(),
        );
        assert!(num(&app.read()["_quality"]["retry"]["k"]) > now());
        assert!(app.quality_ready.lock().unwrap().is_empty());
    });
}

fn stall(st: &mut Value, time: i64) {
    st["_quality"]["rejected"]["another"]["attempts"]["a".repeat(40)] =
        json!({"at":time,"reason":"下载停滞"});
}

#[test]
fn cooling_replaces_cached_offers_and_caps_evict_stale_or_unqueued_records() {
    with_media(|app, _, item| {
        let check = || {
            with_provider(json!([release(4000)]), json!([]), || {
                app.check_quality(&item).unwrap()
            })
        };
        let mut st = pending();
        let t = now();
        stall(&mut st, t);
        app.commit(&st).unwrap();
        app.quality_ready
            .lock()
            .unwrap()
            .insert("k".into(), vec![json!({"until":t+600})]);
        check();
        assert_eq!(app.read()["_quality"]["retry"]["k"], t + 3600);
        assert!(app.quality_ready.lock().unwrap().is_empty());
        let mut st = pending();
        {
            let mut offers = app.quality_ready.lock().unwrap();
            for i in 0..256 {
                st["_quality"]["later"][i.to_string()] = json!(true);
                offers.insert(i.to_string(), vec![json!({"until":t+600})]);
            }
            offers.insert("expired".into(), vec![json!({"until":t-1})]);
            offers.insert("cancelled".into(), vec![json!({"until":t+600})]);
        }
        app.commit(&st).unwrap();
        check();
        {
            let offers = app.quality_ready.lock().unwrap();
            assert_eq!(offers.len(), 256);
            for key in ["k", "expired", "cancelled"] {
                assert!(!offers.contains_key(key));
            }
        }
        st["_quality"]["later"]["0"] = Value::Null;
        app.commit(&st).unwrap();
        check();
        assert!(app.quality_ready.lock().unwrap().contains_key("k"));
    });
}

fn offer(item: &Value, id: &str) -> Value {
    json!({"movie":item,"url":magnet(id),"until":now()+600,"version":{"title":"Demo.2020.1080p","height":1080,"size":4000}})
}

fn cache(app: &Acquisition, choices: Vec<Value>) {
    app.quality_ready
        .lock()
        .unwrap()
        .insert("k".into(), choices);
}

#[test]
fn transfer_revalidates_capacity_scheduling_expiry_and_movie_identity() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir);
    let item = json!({"itemId":"k"});
    let run = |st: &mut Value| {
        assert_eq!(
            transfer(&mut Work::fixture(&app), st, &item).unwrap(),
            json!({})
        )
    };
    let mut st = pending();
    run(&mut st);
    st["_quality"]["later"]["k"] = json!(true);
    run(&mut st);
    cache(&app, vec![json!({"until":1,"movie":item})]);
    run(&mut st);
    cache(&app, vec![offer(&json!({"itemId":"other"}), "a")]);
    run(&mut st);
    assert!(app.quality_ready.lock().unwrap().is_empty());
    cache(&app, vec![offer(&item, "a")]);
    st["live"] = json!(false);
    run(&mut st);
    st["live"] = json!(true);
    st["_upgrades"]["another"] = json!({});
    with_env(&[("MYMEDIA_QUALITY_DOWNLOADS", "1")], || run(&mut st));
    assert!(app.quality_ready.lock().unwrap().contains_key("k"));
}

#[test]
fn cached_transfers_handle_stalls_duplicates_binding_changes_and_rejected_tasks() {
    with_media(|app, _, item| {
        let mut base = pending();
        base["_quality"]["later"]["k"] = json!(true);
        let run = |st: &mut Value| transfer(&mut Work::fixture(app), st, &item);
        let mut st = base.clone();
        stall(&mut st, now());
        cache(app, vec![offer(&item, "a")]);
        with_provider(json!([]), json!([]), || {
            assert_eq!(run(&mut st), Err(failover::COOLING))
        });
        assert!(st["_upgrades"]["k"].is_null());
        let mut st = base.clone();
        cache(app, vec![offer(&item, "a"), offer(&item, "b")]);
        with_provider(
            json!([]),
            json!([{"hash":"a".repeat(40)},{"hash":"b".repeat(40)}]),
            || run(&mut st).unwrap(),
        );
        assert_eq!(
            st["_quality"]["unchanged"]["k"]["detail"],
            "下载器已有相同版本或清单已失效"
        );
        let mut st = base.clone();
        st["_quality"]["standby"]["k"] = json!({"original":[]});
        cache(app, vec![offer(&item, "a")]);
        assert_eq!(run(&mut st), Err("原电影已改变，请取消本次升级"));
        let mut st = base;
        cache(app, vec![offer(&item, "a")]);
        with_http(
            |req| match req.url().path() {
                "/api/v2/torrents/info" => reply(json!([])),
                "/api/v2/torrents/add" => raw("Fails."),
                other => panic!("unexpected request {other}"),
            },
            || assert_eq!(run(&mut st).unwrap()["retrying"], true),
        );
        assert_eq!(
            st["_quality"]["switch"]["k"]["reason"],
            "下载失败，qBittorrent 拒绝任务"
        );
    });
}
