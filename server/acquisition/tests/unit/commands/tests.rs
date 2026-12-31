use super::event;
use crate::{
    delivery, model, now, rows,
    support::{reply, with_env, with_http},
    tests::service,
};
use axum::http::Response;
use serde_json::{Value, json};
use std::{fs, path::Path};
use tempfile::tempdir;

fn anime() -> Value {
    json!({"kind":"anime","title":"Demo","feeds":[{"url":"https://example.org/rss"}]})
}

fn mounted(body: impl FnOnce(&Path)) {
    let temp = tempdir().unwrap();
    let library = temp.path().canonicalize().unwrap().join("anime");
    let stage = library.with_file_name("stage");
    for dir in [&library, &stage] {
        fs::create_dir(dir).unwrap();
        fs::write(dir.join(".media-subscriptions-root"), []).unwrap();
    }
    with_env(
        &[
            ("LIBRARY", library.to_str().unwrap()),
            ("STAGE", stage.to_str().unwrap()),
            ("QB_URL", "http://qb.invalid"),
            ("MIN_GIB", "0"),
        ],
        || body(&library),
    );
}

#[test]
fn deduplicates_events_and_notifications_on_separate_schedules() {
    let mut st = json!({"events":[],"outbox":[],"shows":{"x":{"title":"A","notify":true}}});
    st["shows"]["old"] = json!({"kind":"av","title":"old"});
    event(&mut st, "old", "旧任务", true);
    assert_eq!(st["events"], json!([]));
    st["jobs"] = json!({"other":{"key":"x","_retryAt":1}});
    super::reset(&mut st, "old");
    assert_eq!(st["jobs"]["other"]["_retryAt"], 1);
    st["jobs"]["other"]["_swap"] = json!({"next":{"tag":"pending"}});
    super::reset(&mut st, "x");
    assert_eq!(st["jobs"]["other"]["_swap"]["cancel"], true);
    assert!(st["jobs"]["other"].get("_retryAt").is_none());
    with_env(&[("WEBHOOK", "https://notify.invalid")], || {
        event(&mut st, "x", "new", true);
        event(&mut st, "x", "new", true);
        assert_eq!(rows(&st["events"]).len(), 1);
        st["events"][0]["at"] = json!(now() - 3700);
        event(&mut st, "x", "new", true);
        assert_eq!(rows(&st["events"]).len(), 2);
        assert_eq!(st["outbox"], json!(["A · new"]));
        st["shows"]["x"]["notify"] = json!(false);
        event(&mut st, "x", "quiet", true);
        assert_eq!(rows(&st["outbox"]).len(), 1);
    });
}

#[test]
fn imports_all_seasons_once_and_rejects_changed_selection() {
    let temp = tempdir().unwrap();
    let app = service(&temp, true, false);
    let show = json!({"kind":"series","ref":"tmdb:2","title":"剧"});
    let save = |numbers: Value| app.command("saveSeasons", &json!({"show":show,"seasons":numbers}));
    assert_eq!(app.command("saveSeasons", &json!({})), Err("请选择电视剧"));
    with_http(
        |_| reply(json!({"id":2,"seasons":[]})),
        || assert!(save(json!([])).is_err()),
    );
    with_env(&[("MYMEDIA_TEST_GATEWAY", "1")], || {
        assert_eq!(
            app.command("seasons", &show).unwrap()["seasons"],
            json!([1, 2])
        );
        assert!(save(json!([2])).is_err());
        app.command(
            "import",
            &json!({"rows":[anime(),{"kind":"series","title":"B","ref":"tvmaze:9"}]}),
        )
        .unwrap();
        assert_eq!(save(json!([1, 2])).unwrap()["added"], 2);
        assert_eq!(save(json!([1, 2])).unwrap()["added"], 0);
    });
}

#[test]
fn previews_templates_and_rss_refresh_do_not_schedule_downloads() {
    let temp = tempdir().unwrap();
    let app = service(&temp, true, false);
    assert!(app.command("preview", &json!({"show":{}})).is_err());
    let movie = json!({"title":"B","ref":"tmdb:24","kind":"movie"});
    let mut row = anime();
    assert_eq!(
        app.command("template", &json!({"name":"x","show":movie})),
        Err("无效模板")
    );
    app.command("template", &json!({"name":"x","show":row}))
        .unwrap();
    assert!(app.read()["templates"]["x"]["exclude"].is_array());
    assert!(app.command("torrent", &json!({"source":"bogus"})).is_err());
    assert!(app.command("people", &json!({})).is_err());
    with_http(
        |_| Ok(Response::new("<rss><channel/></rss>".to_string()).into()),
        || {
            for show in [row.clone(), movie.clone()] {
                let result = app.command("preview", &json!({"show":show})).unwrap();
                assert!(result["rows"].is_array());
            }
            row.as_object_mut().unwrap().remove("kind");
            assert_eq!(
                app.command("preview", &json!({"show":row})).unwrap()["errors"],
                json!([])
            );
            app.command("refresh", &json!({})).unwrap();
        },
    );
    let mut st = app.read();
    st["shows"] = json!({"a":anime(),"m":movie});
    app.commit(&st).unwrap();
    *app.personal.lock().unwrap() = json!({"connected":true});
    for body in [json!({}), json!({"key":"a"})] {
        assert_eq!(app.command("refresh", &body), Err("请先连接个人 RSS"));
    }
    app.command("refresh", &json!({"key":"m"})).unwrap();
    app.command("anibt", &json!({"disconnect":true})).unwrap();
    assert_eq!(app.read()["jobs"], json!({}));
}

#[test]
fn validates_and_persists_source_and_interval_settings() {
    let temp = tempdir().unwrap();
    let app = service(&temp, false, true);
    assert!(
        app.command("interval", &json!({"avSource":"multi"}))
            .is_err()
    );
    assert!(
        app.command("quality", &json!({"op":"upgrade","_movie":{"kind":"av"}}))
            .is_err()
    );
    app.command("interval", &json!({"minutes":0})).unwrap();
    assert_eq!(app.read()["interval"], 1);
    app.command("credit", &json!({})).unwrap();
    assert_eq!(app.command("quality", &json!({"op":"plan"})), Ok(json!({})));
}

#[test]
fn deletes_finished_records_and_remembers_ignored_personal_shows() {
    let temp = tempdir().unwrap();
    let app = service(&temp, false, true);
    let delete = |key: &str| app.command("delete", &json!({"key":key}));
    assert_eq!(delete("x"), Err("订阅不存在"));
    let mut st = app.read();
    st["shows"] = json!({"a":{"kind":"anime","bgm":42},"b":{"kind":"anime","bgm":43},"c":{"kind":"av"},"d":{"kind":"anime","bgm":3}});
    st["jobs"] = json!({"1":{"key":"c","state":"完成"},"2":{"key":"a","_swap":{},"_watch":1}});
    st["history"]["c"] = json!({"1":{}});
    st["anibtIgnored"] = json!([43]);
    st["status"]["a"] = json!({"localCheck":12,"finished":true});
    app.commit(&st).unwrap();
    assert_eq!(delete("a"), Err("仍有未结束的任务"));
    delete("c").unwrap();
    delete("d").unwrap();
    assert!(app.read()["history"]["c"].is_null());
    assert!(app.read()["jobs"]["1"].is_null());
    app.command("toggle", &json!({"keys":["a"],"enabled":false}))
        .unwrap();
    let mut st = app.read();
    assert_eq!(st["jobs"]["2"]["_swap"]["cancel"], true);
    assert!(st["status"]["a"]["localCheck"].is_null());
    st["jobs"]["2"]["state"] = json!("取消");
    app.commit(&st).unwrap();
    *app.personal.lock().unwrap() = json!({"connected":true});
    delete("a").unwrap();
    delete("b").unwrap();
    assert_eq!(app.read()["anibtIgnored"], json!([43, 42]));
}

#[test]
fn backfill_and_refresh_filter_by_status_and_task_ownership() {
    let temp = tempdir().unwrap();
    let app = service(&temp, false, false);
    let fill = |body: Value| app.command("backfill", &body);
    assert!(fill(json!({})).is_err());
    let mut st = app.read();
    st["live"] = json!(true);
    st["people"] = json!({"a":{"enabled":true,"at":5},"b":{"enabled":false,"at":7}});
    for key in [
        "disabled", "movie", "done", "error", "busy", "skip", "valid",
    ] {
        st["shows"][key] = json!({"kind":if key=="movie"{"movie"}else{"anime"},"enabled":key!="disabled","skip":if key=="skip"{vec![1]}else{vec![]}});
        st["status"][key] = json!({"gaps":[1],"finished":key=="done","errors":if key=="error"{vec!["offline"]}else{vec![]}});
    }
    st["jobs"]["j"] = json!({"key":"busy","n":1});
    app.commit(&st).unwrap();
    assert!(fill(json!({})).is_err());
    assert!(fill(json!({"key":"missing"})).is_err());
    assert_eq!(fill(json!({"key":"busy"})), Err("当前没有可补齐的订阅"));
    assert_eq!(fill(json!({"all":true})).unwrap()["count"], 1);
    assert_eq!(app.read()["status"]["valid"]["backfillPending"], true);
    app.command("refresh", &json!({"key":"valid"})).unwrap();
    assert_eq!(app.read()["people"]["a"]["at"], 5);
    app.command("refresh", &json!({})).unwrap();
    assert_eq!(app.read()["people"]["a"]["at"], 0);
    assert_eq!(app.read()["people"]["b"]["at"], 7);
}

#[test]
fn preflight_is_read_only_and_cutover_requires_explicit_handoff() {
    let temp = tempdir().unwrap();
    let app = service(&temp, false, false);
    let body = json!({"rows":[anime()],"interval":20,"stopped":true});
    let original = app.read();
    assert_eq!(app.command("preflight", &json!({"rows":[]})), Err("空订阅"));
    assert_eq!(
        app.command(
            "preflight",
            &json!({"rows":[{"kind":"movie","ref":"tmdb:1","title":"B"}]})
        ),
        Err("无效的番剧订阅")
    );
    mounted(|_| {
        with_http(
            |_| reply(json!([])),
            || assert_eq!(app.command("preflight", &body), Err("来源检查失败")),
        );
        with_http(
            |r| {
                if r.url().host_str() == Some("qb.invalid") {
                    reply(json!([]))
                } else {
                    Ok(Response::new("<rss><channel/></rss>".to_string()).into())
                }
            },
            || {
                let plan = app.command("preflight", &body).unwrap();
                assert_eq!(
                    plan,
                    json!({"count":1,"plan":{"Demo S1":{"library":0,"candidates":[]}}})
                );
                assert_eq!(app.command("start", &json!({})), Err("请先停用原调度器"));
                assert_eq!(app.read(), original);
                app.command("cutover", &body).unwrap();
                assert_eq!(app.read()["interval"], 20);
                assert_eq!(app.read()["live"], true);
                assert!(app.command("import", &body).is_err());
                assert!(app.command("preflight", &body).is_err());
                app.command("pause", &json!({})).unwrap();
                assert!(app.command("cutover", &body).is_err());
                app.command("start", &json!({"stopped":true})).unwrap();
                assert_eq!(app.read()["live"], true);
                assert_eq!(app.read()["interval"], 20);
                assert_eq!(app.command("unknown", &json!({})), Err("未知操作"));
            },
        );
    });
}

#[test]
fn version_rollback_replaces_file_and_locks_episode() {
    mounted(|library| {
        let temp = tempdir().unwrap();
        let app = service(&temp, false, false);
        let folder = library.join("Demo/Season 1");
        fs::create_dir_all(&folder).unwrap();
        let target = folder.join("episode.mkv");
        let backup = folder.join("previous.mkv");
        fs::write(&target, b"upgrade").unwrap();
        fs::write(&backup, b"original").unwrap();
        let mut st = app.read();
        st["shows"]["a"] = model::build(&anime(), true, false).unwrap();
        st["history"]["a"]["1"] = json!({"path":target,"backup":backup,"identity":&rows(&delivery::identity(&target).unwrap())[1..],"previous":{"path":target,"identity":&rows(&delivery::identity(&backup).unwrap())[1..]}});
        app.commit(&st).unwrap();
        app.command("rollback", &json!({"key":"a","n":1})).unwrap();
        assert_eq!(fs::read(target).unwrap(), b"original");
        assert_eq!(app.read()["shows"]["a"]["locked"], json!([1]));
        assert!(!backup.exists());
    });
}

#[test]
fn confirmed_deletion_rechecks_all_identities_and_active_jobs_before_commit() {
    let temp = tempdir().unwrap();
    let app = service(&temp, true, false);
    let mut st = app.read();
    let identity =
        json!({"kind":"movie","title":"Movie","ref":"tmdb:2","year":2026,"season":1,"bgm":0});
    let second = json!({"kind":"anime","title":"Anime","ref":null,"year":null,"season":3,"bgm":4});
    st["shows"] = json!({"a":identity,"b":second,"other":anime()});
    app.commit(&st).unwrap();
    let mut batch = json!({"expected":{"a":identity,"b":second}});
    batch["expected"]["b"]["season"] = json!(2);
    assert_eq!(
        app.command("deleteConfirmed", &batch),
        Err("关联订阅已变化")
    );
    assert_eq!(app.read(), st);
    batch["expected"]["b"]["season"] = json!(3);
    st["jobs"]["j"] = json!({"key":"b","n":2,"state":"下载中"});
    app.commit(&st).unwrap();
    assert_eq!(
        app.command("deleteConfirmed", &batch),
        Err("仍有未结束的任务")
    );
    assert_eq!(app.read(), st);
    st["jobs"]["j"]["state"] = json!("完成");
    app.commit(&st).unwrap();
    assert_eq!(app.command("deleteConfirmed", &batch).unwrap()["ok"], true);
    assert_eq!(app.read()["shows"], json!({"other":anime()}));
}

#[test]
fn explicit_subscription_rechecks_finished_work_but_not_a_manual_pause() {
    let temp = tempdir().unwrap();
    let app = service(&temp, false, false);
    with_env(&[("MYMEDIA_TEST_GATEWAY", "1")], || {
        let request = json!({"kind":"movie","originalTitle":"Test","year":2025});
        let reply = app.command("subscribe", &request).unwrap();
        let key = reply["keys"][0].as_str().unwrap();
        let mut st = app.read();
        st["shows"][key]["enabled"] = json!(false);
        app.commit(&st).unwrap();
        app.command("subscribe", &request).unwrap();
        assert_eq!(app.read()["shows"][key]["enabled"], false);
        st["status"][key]["finished"] = json!(true);
        app.commit(&st).unwrap();
        app.command("subscribe", &request).unwrap();
        assert_eq!(app.read()["shows"][key]["enabled"], true);
        assert_eq!(app.read()["status"][key]["at"], 0);
        app.command("subscribe", &json!({"kind":"anime","originalTitle":"Show"}))
            .unwrap();
        app.command(
            "subscribe",
            &json!({"kind":"series","originalTitle":"Test","season":1}),
        )
        .unwrap();
    });
}

#[test]
fn seasons_and_receipt_queries_handle_missing_proofs_and_repeat_requests() {
    let temp = tempdir().unwrap();
    let app = service(&temp, false, false);
    let mut st = app.read();
    st["shows"]["other"] = json!({"kind":"series","ref":"tvmaze:99999","season":1});
    st["history"]["s"] = json!({"1":{},"2":{"_organized":"test"}});
    app.commit(&st).unwrap();
    assert!(
        !app.organized_paths()
            .unwrap()
            .contains("/", "/test", "1:2:3:0:4:5:0")
    );
    app.command(
        "save",
        &json!({"show":{"kind":"anime","title":"Other","bgm":123}}),
    )
    .unwrap();
    with_env(&[("MYMEDIA_TEST_GATEWAY", "1")], || {
        let series = json!({"kind":"series","originalTitle":"Test"});
        assert_eq!(app.command("subscribe", &series).unwrap()["added"], 2);
        assert_eq!(app.command("subscribe", &series).unwrap()["added"], 0);
        let anime = json!({"kind":"anime","originalTitle":"Test"});
        app.command("subscribe", &anime).unwrap();
        assert_eq!(app.command("subscribe", &anime).unwrap()["added"], 0);
    });
    with_http(
        |req| match req.url().path() {
            "/search/shows" => {
                reply(json!([{"show":{"name":"Example","id":55,"premiered":"2024-01-01"}}]))
            }
            "/shows/55" => reply(json!({"id":55,"_embedded":{"seasons":[]}})),
            path => panic!("{path}"),
        },
        || {
            assert_eq!(
                app.command(
                    "subscribe",
                    &json!({"kind":"series","originalTitle":"Example"})
                ),
                Err("未找到可订阅的正季")
            )
        },
    );
}
