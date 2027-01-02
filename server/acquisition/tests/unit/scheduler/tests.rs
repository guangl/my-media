use super::{advance, decide, expected_episodes, finish, preview, review};
use crate::{
    Acquisition, AnimeGuide,
    archive::tests as archive,
    downloads::{
        Qb,
        tests::{HASH, SECOND, local_task, mounted, raw},
        torrent_hash,
    },
    merge,
    model::feed,
    now, num,
    playback::tests::tool,
    s,
    season_packs::tests as packs,
    support::{reply, with_env, with_http},
    tests::service,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    path::Path,
    process::Command,
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};

fn anime() -> Value {
    json!({"kind":"anime","title":"Show","season":1,"start":1,"enabled":true,"skip":[],"exclude":[],"include":[],"prefer":[],"feeds":[{"url":"https://feed.invalid/feed"}]})
}
fn rss(rows: &[(i64, &str, &str)]) -> String {
    let items=rows.iter().map(|(n,title,hash)|format!("<item><title>{title}</title><episode>{n}</episode><link>magnet:?xt=urn:btih:{hash}</link></item>")).collect::<String>();
    format!("<rss><channel>{items}</channel></rss>")
}
fn movie() -> Value {
    json!({"kind":"movie","title":"Test","year":2025,"enabled":true,"season":1,"total":1,"ref":"tmdb:1"})
}

#[test]
fn applies_episode_range_locks_quality_ceiling_and_source_wait() {
    let mut v = anime();
    let url = format!("magnet:?xt=urn:btih:{HASH}");
    let row = json!({"n":2,"title":"Show 1080p","url":url});
    let mut seen = json!({});
    let mut check = |v: &Value, n, local, busy, mut r: Value, old: Value| {
        decide(v, &mut r, n, local, busy, &old, &mut seen)
    };
    for n in [0, 5001] {
        assert_eq!(
            check(&v, n, false, false, row.clone(), Value::Null),
            Err("待确认集数或特别篇")
        );
    }
    v["skip"] = json!([1]);
    assert_eq!(
        check(&v, 1, false, false, row.clone(), Value::Null),
        Err("已忽略")
    );
    assert_eq!(
        check(&v, 2, false, true, row.clone(), Value::Null),
        Err("已有下载任务")
    );
    assert_eq!(
        check(&v, 2, false, false, json!({"seeders":0}), Value::Null),
        Err("暂无做种")
    );
    for show in [&movie(), &v] {
        assert_eq!(
            check(show, 2, true, false, row.clone(), Value::Null),
            Err("已入库")
        );
    }
    merge(&mut v, json!({"upgrade":true,"locked":[2]}));
    assert_eq!(
        check(&v, 2, true, false, row.clone(), Value::Null),
        Err("已入库")
    );
    v["locked"] = json!([]);
    assert_eq!(
        check(&v, 2, true, false, row.clone(), Value::Null),
        Err("旧版本质量未知，保留")
    );
    v["ceiling"] = json!(720);
    assert_eq!(
        check(&v, 2, true, false, row.clone(), json!({"score":720000000})),
        Err("已达目标质量")
    );
    assert_eq!(
        check(
            &v,
            2,
            true,
            false,
            row.clone(),
            json!({"score":10,"url":url})
        ),
        Err("未达到升级条件")
    );
    v["ceiling"] = json!(0);
    assert_eq!(
        check(&v, 2, true, false, row.clone(), json!({"score":2000000000})),
        Err("未达到升级条件")
    );
    check(&v, 2, true, false, row.clone(), json!({"score":1})).unwrap();
    let mut secondary = row;
    secondary["index"] = json!(1);
    v["wait"] = json!(2);
    assert_eq!(
        check(&v, 2, false, false, secondary.clone(), Value::Null),
        Err("等待首选来源")
    );
    v["wait"] = json!(0);
    check(&v, 2, false, false, secondary, Value::Null).unwrap();
    assert!(num(&seen["2"]) > 0);
}

#[test]
fn ranks_only_eligible_candidates_and_updates_preview_from_inventory() {
    let temp = tempfile::tempdir().unwrap();
    let app = service(&temp, true, false);
    app.cycle().unwrap();
    let mut st = app.read();
    let mut show = anime();
    show["_exclude"] = json!([SECOND]);
    st["inventory"]["Show/1"] = json!(["other", "Show S02E02.mp4", "Show S01E02.mkv"]);
    st["seen"]["s"] = json!({});
    st["status"]["s"] = json!({"aired":[0,1,2,5002],"gaps":[3]});
    let feed = rss(&[
        (0, "Unknown", HASH),
        (1, "Show 720p", HASH),
        (1, "Show 1080p", HASH),
        (1, "Show 480p", HASH),
        (2, "Show 2", HASH),
        (3, "Show 3", SECOND),
        (5001, "Overflow", HASH),
        (3, "OVA", HASH),
    ]);
    with_http(
        move |_| raw(feed.clone()),
        || {
            let r = review(&app, &st, "s", &show).unwrap();
            assert_eq!(r.picks[&1]["title"], "Show 1080p");
            assert_eq!(r.info["have"], json!([2]));
            assert_eq!(r.info["gaps"], json!([1]));
            assert_eq!(r.public[1]["reason"], "有更优版本");
            assert_eq!(r.public[3]["reason"], "有更优版本");
            assert_eq!(r.info["decisions"][2]["reason"], "选中");
            show["end"] = json!(3);
            st["shows"]["s"] = show.clone();
            st["shows"]["other"] = json!({"enabled":false});
            app.commit(&st).unwrap();
            preview(&app, "s").unwrap();
            assert_eq!(app.read()["status"]["s"]["have"], json!([2]));
            preview(&app, "").unwrap();
        },
    );
    let copy = app.clone();
    with_http(
        move |_| {
            let mut st = copy.read();
            st["shows"]["s"]["title"] = json!("Changed");
            copy.commit(&st)?;
            raw("<rss><channel/></rss>")
        },
        || preview(&app, "s").unwrap(),
    );
    assert_eq!(app.read()["status"]["s"]["gaps"], json!([1]));
}

#[test]
fn auxiliary_outages_preserve_primary_results_and_clear_after_recovery() {
    let temp = tempfile::tempdir().unwrap();
    let app = service(&temp, true, false);
    let mut st = app.read();
    let mut show = anime();
    merge(
        &mut show,
        json!({"automatic":true,"bgm":42,"feeds":[{"url":feed(42)}]}),
    );
    st["shows"]["s"] = show.clone();
    st["status"]["s"] = json!({"errors":["蜜柑 · 来源 HTTP 302，拒绝重定向"]});
    app.commit(&st).unwrap();
    with_http(
        |req| match req.url().path() {
            "/rss/anime.xml" => raw(rss(&[])),
            "/Home/Search" => Err("来源 HTTP 302，拒绝重定向"),
            "/api/anime/groups" => reply(json!({})),
            path => panic!("unexpected request {path}"),
        },
        || {
            preview(&app, "s").unwrap();
            let mut st = app.read();
            let info = &st["status"]["s"];
            assert_eq!(info["errors"], json!([]));
            assert_eq!(
                info["warnings"],
                json!(["蜜柑 · 来源 HTTP 302，拒绝重定向"])
            );
            assert_eq!(
                st["events"][0]["text"],
                "Show · 来源警告 · 蜜柑 · 来源 HTTP 302，拒绝重定向"
            );
            assert_eq!(st["outbox"], json!([]));
            st["events"][0]["at"] = json!(0);
            app.commit(&st).unwrap();
            preview(&app, "s").unwrap();
            assert_eq!(app.read()["events"], st["events"]);
        },
    );
    with_http(
        |req| match req.url().path() {
            "/rss/anime.xml" => raw(rss(&[(1, "Show 1080p", HASH)])),
            "/Home/Search" => Err("offline"),
            _ => reply(json!({})),
        },
        || {
            let result = review(&app, &app.read(), "s", &show).unwrap();
            assert_eq!(result.picks[&1]["title"], "Show 1080p");
            assert_eq!(result.info["warnings"], json!(["蜜柑 · offline"]));
            assert_eq!(result.info["errors"], json!([]));
        },
    );
    with_http(
        |req| match req.url().path() {
            "/rss/anime.xml" => raw(rss(&[])),
            "/Home/Search" => raw("/Home/Bangumi/0"),
            "/api/anime/groups" => reply(json!({})),
            path => panic!("unexpected request {path}"),
        },
        || preview(&app, "s").unwrap(),
    );
    let st = app.read();
    assert!(st["status"]["s"].get("warnings").is_none());
    assert_eq!(st["status"]["s"]["errors"], json!([]));
    assert_eq!(st["events"].as_array().unwrap().len(), 1);
    with_http(
        |req| match req.url().path() {
            "/rss/anime.xml" => raw("not an RSS feed"),
            _ => Err("offline"),
        },
        || preview(&app, "s").unwrap(),
    );
    let st = app.read();
    assert_eq!(
        st["status"]["s"]["errors"],
        json!(["来源 1 · 需要 RSS 2.0", "蜜柑 · offline"])
    );
    assert!(st["status"]["s"].get("warnings").is_none());
    assert_eq!(
        st["events"][1]["text"],
        "Show · 来源检查失败 · 来源 1 · 需要 RSS 2.0"
    );
}

#[test]
fn preview_excludes_wrong_year_future_releases_and_unaired_episodes() {
    let temp = tempfile::tempdir().unwrap();
    let app = service(&temp, true, false);
    let mut st = app.read();
    with_env(
        &[("MYMEDIA_TEST_GATEWAY", "1"), ("VIDEO_SEASON_PACKS", "1")],
        || {
            let mut show = movie();
            show["_english"] = json!("Test");
            let r = review(&app, &st, "s", &show).unwrap();
            assert_eq!(r.info["matches"], json!([1]));
            assert_eq!(r.picks[&1]["_movieLabel"], json!(["tmdb:1", 2025, "Test"]));
            assert_eq!(r.public.len(), 1);
            show["releaseDate"] = json!("2099-01-01");
            assert!(review(&app, &st, "s", &show).unwrap().public.is_empty());
            let mut series = json!({"kind":"series","title":"Test","season":2,"year":2025});
            let r = review(&app, &st, "s", &series).unwrap();
            assert_eq!(r.info["aired"], json!([1, 2]));
            assert_eq!(r.public[2]["reason"], "未确认播出");
            series["skip"] = json!([1]);
            st["jobs"]["j"] = json!({"key":"s","n":2});
            assert!(review(&app, &st, "s", &series).unwrap().public.is_empty());
        },
    );
    st["history"]["s"] = json!({"1":{}});
    let r = review(&app, &st, "s", &movie()).unwrap();
    assert_eq!(r.info["available"], true);
    assert!(r.picks.is_empty());
}

#[test]
fn finishes_only_complete_subscriptions_not_pending_errors_or_upgrades() {
    let base = json!({"events":[],"shows":{"s":{"start":1,"end":3,"enabled":true,"skip":[1]}},"status":{"s":{"have":[2,3]}}});
    for (path, value) in [
        ("/shows/s/end", json!(0)),
        ("/shows/s/skip", json!([])),
        ("/shows/s/upgrade", json!(true)),
        ("/shows/s/renew", json!(true)),
        ("/jobs/j", json!({"key":"s","n":2})),
        ("/status/s/have", json!([1, 2])),
        ("/status/s/errors", json!(["error"])),
    ] {
        let mut st = base.clone();
        let mut node = &mut st;
        for k in path[1..].split('/') {
            node = &mut node[k];
        }
        *node = value;
        finish(&mut st, "s");
        assert_eq!(st["shows"]["s"]["enabled"], true, "{path}");
    }
    let mut st = base;
    st["status"]["s"]["warnings"] = json!(["蜜柑 · offline"]);
    finish(&mut st, "s");
    assert_eq!(st["shows"]["s"]["enabled"], false);
    assert_eq!(st["status"]["s"]["finished"], true);
    assert!(st["status"]["s"].get("warnings").is_none());
}

fn initial(app: &Acquisition) -> Value {
    let mut st = app.read();
    st["live"] = json!(true);
    st["shows"] = json!({"s":anime()});
    st["jobs"] =
        json!({"j":{"key":"s","tag":"j","state":"等待下载器","n":1,"hash":HASH,"at":now()}});
    st
}
fn completed() -> Value {
    let mut t = local_task("j", HASH, "pausedUP");
    t["progress"] = json!(1);
    t
}

#[test]
fn advance_rejects_inconsistent_jobs_and_gives_stage_sync_a_grace_period() {
    mounted(|app, _| {
        let qb = Qb::connect(1).unwrap();
        let base = initial(&app);
        let run = |st: &mut Value, tasks: &[Value]| advance(&app, &qb, st, "j", tasks);
        for patch in [
            json!({"key":"missing"}),
            json!({"tag":"other"}),
            json!({"_swap":{}}),
            json!({"_disc":true}),
        ] {
            let mut st = base.clone();
            merge(&mut st["jobs"]["j"], patch);
            assert_eq!(run(&mut st, &[]), Err("请先重新核对下载文件"));
        }
        let mut st = base.clone();
        run(&mut st, &[]).unwrap();
        st["jobs"]["j"]["at"] = json!(0);
        assert!(run(&mut st, &[]).is_err());
        assert_eq!(
            run(&mut st, &[local_task("j", HASH, "error")]),
            Err("下载器报告任务异常")
        );
        st["jobs"]["j"]["_manual"] = json!(true);
        run(&mut st, &[completed()]).unwrap();
        assert_eq!(st["jobs"]["j"]["state"], "pausedUP");
        let mut st = base.clone();
        st["shows"]["s"]["ref"] = json!("tmdb:42");
        run(&mut st, &[completed()]).unwrap();
        assert_eq!(st["jobs"]["j"]["state"], "等待入库");
        st["jobs"]["j"]["_movieLabel"] = json!(["tmdb:42", 100, "Alias"]);
        st["jobs"]["j"]["_stageWaitSince"] = json!(now() - 1801);
        assert_eq!(run(&mut st, &[completed()]), Err("下载目录尚未同步"));
        for change in [json!({"enabled":false}), json!({"skip":[1]}), json!({})] {
            let mut st = base.clone();
            merge(&mut st["shows"]["s"], change);
            merge(&mut st["jobs"]["j"], json!({"_pack":{},"_episodes":[1,2]}));
            assert_eq!(
                run(&mut st, &[completed()]),
                Err("整季交付条件已变化，请核对订阅")
            );
        }
    })
}

#[test]
fn advance_selects_a_single_archive_file_before_starting_or_verifying() {
    mounted(|app, _| {
        let qb = Qb::connect(1).unwrap();
        let mut st = initial(&app);
        let mut row = json!({"key":"s","tag":"j","n":1,"_expected":HASH,"url":"https://archive.org/download/abc/abc_archive.torrent","_file":{"path":"abc/Ocean.mp4","size":2,"sha1":HASH},"_selecting":true,"_disc":true});
        st["jobs"]["j"] = row.clone();
        let stopped = local_task("j", HASH, "stoppedDL");
        for ready in [false, true] {
            with_http(
                move |req| match req.url().path() {
                    "/api/v2/torrents/info" => reply(json!([local_task("j", HASH, "stoppedDL")])),
                    "/api/v2/torrents/files" if ready => reply(
                        json!([{"name":"abc/Ocean.mp4","progress":0,"size":2,"index":0,"priority":1}]),
                    ),
                    "/api/v2/torrents/files" => reply(json!([])),
                    "/api/v2/torrents/start" => raw(""),
                    path => panic!("{path}"),
                },
                || advance(&app, &qb, &mut st, "j", std::slice::from_ref(&stopped)).unwrap(),
            );
            assert_eq!(st["jobs"]["j"]["_selecting"].is_null(), ready);
        }
        assert_eq!(app.read()["jobs"]["j"]["state"], "等待下载器");
        row["_selecting"] = json!(false);
        st["jobs"]["j"] = row;
        for blocked in [json!({"enabled":false}), json!({"enabled":true,"skip":[1]})] {
            merge(&mut st["shows"]["s"], blocked);
            assert_eq!(
                advance(&app, &qb, &mut st, "j", &[completed()]),
                Err("请先核对订阅状态")
            );
        }
        st["shows"]["s"] = anime();
        advance(&app, &qb, &mut st, "j", &[completed()]).unwrap();
        assert_eq!(st["jobs"]["j"]["state"], "核验文件");
    })
}

#[test]
fn completed_archive_is_verified_before_the_only_receipt_is_written() {
    // The archive thread uses the default relative stage. Isolate its working
    // directory without changing cwd or environment for parallel tests.
    if env::var_os("MYMEDIA_TEST_ARCHIVE_CWD").is_none() {
        let dir = tempfile::tempdir().unwrap();
        let name =
            "scheduler::tests::completed_archive_is_verified_before_the_only_receipt_is_written";
        let result = Command::new(env::current_exe().unwrap())
            .current_dir(dir.path())
            .env("MYMEDIA_TEST_ARCHIVE_CWD", "1")
            .args(["--exact", name])
            .output()
            .unwrap();
        let report = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && report.contains("1 passed"),
            "{report} {}",
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    mounted(|app, base| {
        let stage = env::current_dir().unwrap().join("downloads");
        fs::create_dir(&stage).unwrap();
        fs::write(stage.join(".media-subscriptions-root"), []).unwrap();
        let qb = Qb::connect(1).unwrap();
        let mut st = initial(&app);
        let mut show = archive::show();
        show["enabled"] = json!(true);
        st["shows"]["s"] = show;
        let data = b"test";
        let source = stage.join("j/abc/Ocean.mp4");
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        fs::write(&source, data).unwrap();
        merge(
            &mut st["jobs"]["j"],
            json!({"url":"https://archive.org/download/abc/abc_archive.torrent","_file":{"path":"abc/Ocean.mp4","size":data.len(),"sha1":"a94a8fe5ccb19ba61c4c0873d391e987982fbbd3"}}),
        );
        probe_stub(base);
        with_env(
            &[
                ("STAGE", stage.to_str().unwrap()),
                ("TEST_MEDIA_PATH", base.to_str().unwrap()),
            ],
            || {
                advance(&app, &qb, &mut st, "j", &[completed()]).unwrap();
                assert_eq!(st["jobs"]["j"]["state"], "核验文件");
                assert!(st["history"]["s"]["1"].is_null());
                let deadline = Instant::now() + Duration::from_secs(5);
                while st["jobs"]["j"]["state"] == "核验文件" {
                    assert!(Instant::now() < deadline);
                    thread::sleep(Duration::from_millis(5));
                    advance(&app, &qb, &mut st, "j", &[completed()]).unwrap();
                }
                assert_eq!(st["jobs"]["j"]["state"], "完成");
                assert_eq!(fs::read(s(&st["history"]["s"]["1"]["path"])).unwrap(), data);
            },
        );
    });
}

#[test]
fn tries_public_archive_only_when_seeded_primary_results_are_unavailable() {
    mounted(|app, _| {
        let mut st = app.read();
        let mut show = archive::show();
        with_env(&[("VIDEO_INTERNET_ARCHIVE", "1")], || {
            with_http(
                |req| match req.url().path() {
                    "/advancedsearch.php" => reply(json!({"response":{"docs":[archive::doc()]}})),
                    "/metadata/abc" => reply(archive::record()),
                    _ => Err("index unavailable"),
                },
                || {
                    let r = review(&app, &st, "s", &show).unwrap();
                    assert_eq!(r.picks[&1]["_file"]["path"], "abc/Ocean.mp4");
                    assert_eq!(r.info["errors"], json!([]));
                },
            );
            with_http(
                |req| {
                    if req.url().path() == "/advancedsearch.php" {
                        Err("archive unavailable")
                    } else {
                        reply(json!({"torrents":[]}))
                    }
                },
                || {
                    let r = review(&app, &st, "s", &show).unwrap();
                    assert_eq!(r.info["errors"], json!(["archive unavailable"]));
                },
            );
            with_http(
                |req| {
                    if req.url().path() == "/feed" {
                        return raw("<rss><channel/></rss>");
                    }
                    assert_eq!(req.url().path(), "/service/search");
                    reply(
                        json!({"torrents":[{"name":"Ocean (1930) 1080p","infohash":HASH,"seeders":1}]}),
                    )
                },
                || {
                    assert!(
                        review(&app, &st, "s", &show)
                            .unwrap()
                            .picks
                            .contains_key(&1)
                    );
                    show["_exclude"] = json!([HASH]);
                    assert!(review(&app, &st, "s", &show).unwrap().picks.is_empty());
                    show["_exclude"] = Value::Null;
                    st["history"]["s"]["1"] = json!({});
                    assert!(review(&app, &st, "s", &show).unwrap().picks.is_empty());
                    assert!(review(&app, &st, "a", &anime()).unwrap().picks.is_empty());
                },
            )
        })
    })
}

fn season_results<T>(mode: &'static str, f: impl FnOnce() -> T) -> T {
    let torrent = packs::sample();
    let hash = torrent_hash(&torrent).unwrap();
    with_env(
        &[("VIDEO_INTERNET_ARCHIVE", "1"), ("VIDEO_SEASON_PACKS", "1")],
        || {
            with_http(
                move |req| match req.url().path() {
                    "/api/v2/torrents/info" => reply(json!([])),
                    "/shows/42" if req.url().query() == Some("embed=akas") => match mode {
                        "failed" => Err("season unavailable"),
                        "none" => reply(json!({})),
                        _ => reply(packs::doc()),
                    },
                    "/shows/42" if mode == "metadata" => Err("bad metadata"),
                    "/shows/42" => reply(
                        json!({"id":42,"status":"Ended","_embedded":{"seasons":[{"number":2,"id":55}]}}),
                    ),
                    "/seasons/55/episodes" => reply(json!([
                        {"season":2,"number":1,"type":"regular","airdate":"2018-01-01"},
                        {"season":2,"number":2,"type":"regular","airdate":if mode=="partial"{"2099-01-01"}else{"2018-01-02"}}
                    ])),
                    "/service/search" => reply(json!({"torrents":[]})),
                    "/advancedsearch.php" => reply(json!({"response":{"docs":[]}})),
                    "/resources" => reply(
                        json!({"resources":[{"type":"日剧","title":"合集","magnet":format!("magnet:?xt=urn:btih:{hash}")}]}),
                    ),
                    "/search.php" => raw(format!(r#"href="/torrent/2020/02/02/{hash}.torrent""#)),
                    path if path.ends_with(".torrent") => raw(torrent.clone()),
                    _ => Err("no further matches"),
                },
                f,
            )
        },
    )
}

#[test]
fn considers_season_packs_only_for_verified_whole_unoccupied_seasons() {
    mounted(|app, _| {
        for mode in [
            "metadata", "failed", "none", "partial", "have", "busy", "skip", "excluded", "all",
        ] {
            let mut st = app.read();
            let mut show = packs::show();
            match mode {
                "metadata" => show["total"] = json!(0),
                "have" => st["history"]["s"]["1"] = json!({}),
                "busy" => st["jobs"]["j"] = json!({"key":"s","n":2}),
                "skip" => show["skip"] = json!([1]),
                "excluded" => show["_exclude"] = json!([HASH]),
                _ => {}
            }
            if mode == "all" {
                let disabled = season_results(mode, || {
                    with_env(&[("VIDEO_SEASON_PACKS", "0")], || {
                        review(&app, &st, "s", &show).unwrap()
                    })
                });
                assert!(disabled.picks.is_empty());
            }
            let r = season_results(mode, || review(&app, &st, "s", &show).unwrap());
            assert_eq!(!r.picks.is_empty(), mode == "all", "{mode} {:?}", r.info);
            if mode == "failed" {
                assert!(
                    r.info["errors"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("season unavailable"))
                );
            }
        }
    })
}

fn probe_stub(base: &Path) {
    let data = json!({"format":{"duration":"600"},"streams":[{"codec_type":"video","height":1080,"width":1920,"codec_name":"h264"},{"codec_type":"audio","codec_name":"aac"}]});
    tool(base, "ffprobe", &format!("echo '{data}'"));
}
#[test]
fn writes_each_sibling_receipt_before_the_season_parent_and_resumes_after_a_restart() {
    mounted(|app, base| {
        let qb = Qb::connect(1).unwrap();
        let mut show = packs::show();
        show["enabled"] = json!(true);
        let r = season_results("all", || review(&app, &app.read(), "s", &show).unwrap());
        let mut job = r.picks[&1].clone();
        let hash = job["_pack"]["digest"].clone();
        merge(&mut job, json!({"tag":"j","key":"s","hash":hash}));
        let mut st = app.read();
        st["shows"]["s"] = show;
        st["status"]["s"] = r.info;
        st["jobs"]["j"] = job.clone();
        let dir = base.join("STAGE/j").join(s(&job["_pack"]["root"]));
        fs::create_dir_all(&dir).unwrap();
        for (name, size) in job["_pack"]["sizes"].as_object().unwrap() {
            File::create(dir.join(name))
                .unwrap()
                .set_len(size.as_u64().unwrap())
                .unwrap();
        }
        probe_stub(base);
        let mut task = completed();
        task["hash"] = hash;
        with_env(&[("TEST_MEDIA_PATH", base.to_str().unwrap())], || {
            advance(&app, &qb, &mut st, "j", std::slice::from_ref(&task)).unwrap();
            assert!(st["history"]["s"]["1"]["path"].is_string());
            let mut interrupted = app.read();
            assert!(interrupted["history"]["s"]["1"].is_null());
            assert_eq!(interrupted["history"]["s"]["2"], st["history"]["s"]["2"]);
            assert_eq!(interrupted["jobs"].as_object().unwrap().len(), 2);
            // Recreate a restart before installation of the parent file.
            fs::remove_file(s(&st["history"]["s"]["1"]["path"])).unwrap();
            advance(&app, &qb, &mut interrupted, "j", &[task]).unwrap();
            assert_eq!(interrupted["jobs"].as_object().unwrap().len(), 2);
            assert_eq!(interrupted["jobs"]["j"]["state"], "完成");
            assert_eq!(interrupted["status"]["s"]["finished"], true);
        })
    })
}

#[test]
fn webhook_pops_only_an_acknowledged_unchanged_outbox_head() {
    mounted(|app, _| {
        let mut st = app.read();
        st["outbox"] = json!(["first", "second"]);
        app.commit(&st).unwrap();
        app.cycle().unwrap();
        with_env(&[("WEBHOOK", "https://notify.invalid/hook")], || {
            with_http(|_| Err("offline"), || app.cycle().unwrap());
            assert_eq!(app.read()["outbox"], st["outbox"]);
            with_http(|_| raw(""), || app.cycle().unwrap());
            assert_eq!(app.read()["outbox"], json!(["second"]));
            let copy = app.clone();
            with_http(
                move |_| {
                    let mut st = copy.read();
                    st["outbox"] = json!(["replacement"]);
                    copy.commit(&st)?;
                    raw("")
                },
                || app.cycle().unwrap(),
            );
            assert_eq!(app.read()["outbox"], json!(["replacement"]));
        })
    })
}

#[test]
fn cycle_persists_completion_and_failure_and_leaves_manual_changes_untouched() {
    mounted(|app, base| {
        let mut st = initial(&app);
        st["jobs"]["gone"] = json!({"key":"s","tag":"gone","n":2,"at":0});
        st["jobs"]["swap"] = json!({"key":"s","tag":"swap","n":3,"_swap":{"phase":"offer","at":now(),"next":{"tag":"n"}}});
        st["jobs"]["changed"] = json!({"key":"s","tag":"changed","n":4});
        st["_upgrades"]["u"] = json!({"tag":"u"});
        st["status"]["s"]["at"] = json!(now());
        app.commit(&st).unwrap();
        fs::create_dir_all(base.join("STAGE/j")).unwrap();
        fs::write(base.join("STAGE/j/Show S01E01.mkv"), b"video").unwrap();
        probe_stub(base);
        let copy = app.clone();
        let mut first = true;
        with_env(&[("TEST_MEDIA_PATH", base.to_str().unwrap())], || {
            with_http(
                move |_| {
                    if first {
                        first = false;
                        let mut st = copy.read();
                        st["jobs"]["changed"]["state"] = json!("取消");
                        copy.commit(&st)?;
                    }
                    reply(json!([completed()]))
                },
                || app.cycle().unwrap(),
            )
        });
        let saved = app.read();
        assert_eq!(saved["jobs"]["j"]["state"], "完成");
        assert_eq!(saved["jobs"]["gone"]["state"], "异常");
        assert_eq!(saved["jobs"]["changed"]["state"], "取消");
        assert_eq!(saved["jobs"]["swap"]["_swap"]["phase"], "offer");
        let copy = app.clone();
        with_http(
            move |_| {
                let mut st = copy.read();
                st["live"] = json!(false);
                copy.commit(&st)?;
                reply(json!([]))
            },
            || app.cycle().unwrap(),
        );
        assert_eq!(app.read()["live"], false);
    })
}

fn local_episode(base: &Path, n: i64) {
    let folder = base.join("LIBRARY/Show/Season 1");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(format!("Show S01E{n:02}.mkv")), b"video").unwrap();
}

#[test]
fn confirmed_inventory_recovers_from_an_earlier_feed_outage() {
    mounted(|app, base| {
        local_episode(base, 1);
        let mut show = anime();
        show["total"] = json!(1);
        let mut st = app.read();
        st["shows"]["s"] = show.clone();
        st["status"]["s"] = json!({"confirmedTotal":1,"errors":["蜜柑 · offline"]});
        with_http(
            |_| panic!("complete library should not need the feed"),
            || {
                let mut info = review(&app, &st, "s", &show).unwrap().info;
                assert_eq!(info["errors"], json!([]));
                info["confirmedTotal"] = json!(1);
                st["status"]["s"] = info;
                finish(&mut st, "s");
                assert_eq!(st["status"]["s"]["finished"], true);
            },
        );
    })
}

#[test]
fn special_requires_a_guide_and_keeps_its_archive_number_when_paused() {
    mounted(|app, base| {
        let mut show = anime();
        merge(
            &mut show,
            json!({"season":0,"start":35,"end":35,"total":1,"bgm":42,
                "automatic":true,"feeds":[{"url":feed(42),"offset":0}]}),
        );
        let mut st = app.read();
        st["live"] = json!(true);
        st["shows"]["s"] = show;
        app.commit(&st).unwrap();
        app.discover_due(|_| panic!("missing special mapping"))
            .unwrap();
        let mut st = app.read();
        assert_eq!(st["status"]["s"]["errors"][0], "缺少番剧特别篇映射");
        st["status"]["s"]["retryAt"] = json!(now());
        app.commit(&st).unwrap();
        let mut offers = Vec::new();
        with_http(
            |req| {
                assert_eq!(req.url().as_str(), feed(42));
                raw(format!(
                    "<rss><channel><item><title>Show SP 1080p</title><bgmId>42</bgmId>
                     <episode>1</episode><link>magnet:?xt=urn:btih:{HASH}</link></item></channel></rss>"
                ))
            },
            || {
                app.discover_with_guide(
                    |_| {
                        Ok(Some(AnimeGuide {
                            first: 35,
                            total: 35,
                            aired: true,
                            archive_first: 1,
                        }))
                    },
                    |offer| {
                        offers.push(offer);
                        Ok(())
                    },
                )
                .unwrap()
            },
        );
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].picks[&35]["ep"], 35);
        assert_eq!(offers[0].status["gaps"], json!([35]));
        let mut st = app.read();
        st["shows"]["s"]["enabled"] = json!(false);
        app.commit(&st).unwrap();
        let folder = base.join("LIBRARY/Show/Season 00");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("Show S00E35.mkv"), b"video").unwrap();
        app.discover_due(|_| panic!("paused")).unwrap();
        let info = &app.read()["status"]["s"];
        assert_eq!(info["have"], json!([35]));
        assert_eq!(info["gaps"], json!([]));
        assert_eq!(info["finished"], true);
    })
}

#[test]
fn local_recheck_never_overwrites_a_concurrent_edit() {
    mounted(|app, base| {
        local_episode(base, 2);
        let mut v = anime();
        merge(&mut v, json!({"enabled":false,"end":2,"skip":[1]}));
        let mut initial = app.read();
        initial["live"] = json!(true);
        initial["shows"]["s"] = v.clone();
        for reason in ["paused", "changed", "status", "busy"] {
            let mut st = initial.clone();
            match reason {
                "paused" => st["live"] = json!(false),
                "changed" => st["shows"]["s"]["enabled"] = json!(true),
                "status" => st["status"]["s"] = json!({"errors":["conflict"]}),
                _ => st["jobs"]["j"] = json!({"key":"s","n":1}),
            }
            app.commit(&st).unwrap();
            app.refresh_local("s", &v, &Value::Null).unwrap();
            assert_eq!(app.read(), st, "{reason}");
        }
        app.commit(&initial).unwrap();
        app.refresh_local("s", &v, &Value::Null).unwrap();
        assert_eq!(app.read()["status"]["s"]["finished"], true);
    })
}

#[test]
fn cycle_rechecks_paused_series_only_when_due_and_keeps_open_subscriptions() {
    mounted(|app, base| {
        local_episode(base, 1);
        local_episode(base, 2);
        local_episode(base, 3);
        let mut st = app.read();
        st["live"] = json!(true);
        let mut paused = anime();
        merge(&mut paused, json!({"enabled":false,"total":2,"skip":[1]}));
        for (key, patch) in [
            ("done", json!({"skip":[],"total":3})),
            ("upgrade", json!({"upgrade":true})),
            ("renew", json!({"renew":true})),
            ("gap", json!({"skip":[],"total":4})),
            ("unknown", json!({"total":0,"end":2})),
            ("open", json!({"total":0})),
            ("bad", json!({"title":"."})),
            ("finished", json!({})),
            ("busy", json!({})),
            ("recent", json!({})),
            ("movie", json!({"kind":"movie"})),
            ("future", json!({"enabled":true,"releaseDate":"2099-01-01"})),
            ("hidden", json!({"enabled":true,"kind":"av"})),
            ("error", json!({"enabled":true,"kind":"unknown"})),
        ] {
            let mut show = paused.clone();
            merge(&mut show, patch);
            st["shows"][key] = show;
        }
        st["jobs"]["busy"] = json!({"key":"busy","n":2,"tag":"busy","at":now()});
        st["status"]["recent"]["localCheck"] = json!(now());
        st["status"]["done"]["confirmedTotal"] = json!(3);
        st["status"]["done"]["warnings"] = json!(["蜜柑 · offline"]);
        st["status"]["finished"]["finished"] = json!(true);
        app.commit(&st).unwrap();
        with_http(|_| reply(json!([])), || app.cycle().unwrap());
        let info = &app.read()["status"];
        assert_eq!(info["done"]["finished"], true);
        assert!(info["done"].get("warnings").is_none());
        assert_eq!(info["done"]["have"], json!([1, 2, 3]));
        assert_eq!(info["unknown"]["have"], json!([1, 2, 3]));
        assert_eq!(info["open"]["finished"], false);
        assert_eq!(info["gap"]["gaps"], json!([4]));
        assert_eq!(info["upgrade"]["finished"], false);
        assert_eq!(info["renew"]["finished"], false);
        assert!(info["error"]["errors"][0].is_string());
        for key in [
            "bad", "finished", "busy", "recent", "movie", "future", "hidden",
        ] {
            assert_eq!(info[key], st["status"][key], "{key}");
        }
    })
}

#[test]
fn cycle_syncs_due_personal_feeds_and_skips_disabled_or_private_people() {
    mounted(|app, _| {
        let mut st = app.read();
        st["live"] = json!(true);
        st["people"] = json!({
            "disabled":{"enabled":false},
            "private":{"enabled":true,"kind":"av","role":"actress"},
            "fresh":{"enabled":true,"kind":"movie","at":now()},
            "early":{"enabled":true,"kind":"movie","role":"actor","at":1},
            "late":{"enabled":true,"kind":"movie","role":"actor","at":2}
        });
        app.commit(&st).unwrap();
        *app.personal.lock().unwrap() = json!({"connected":true});
        with_http(
            |req| match req.url().path() {
                "/api/v2/torrents/info" => reply(json!([])),
                _ => raw("<rss><channel/></rss>"),
            },
            || {
                app.cycle().unwrap();
                assert_eq!(app.personal.lock().unwrap()["error"], "个人 RSS 同步失败");
                assert_eq!(app.read()["people"]["late"]["at"], 2);
                assert_eq!(app.read()["people"]["private"], st["people"]["private"]);
                app.cycle().unwrap();
                let mut current = app.read();
                current["_personalFeed"] = json!({"key":"test","limit":1});
                app.commit(&current).unwrap();
                app.personal.lock().unwrap()["at"] = json!(0);
                app.cycle().unwrap();
                assert_eq!(app.personal.lock().unwrap()["matched"], 0);
            },
        )
    })
}

#[test]
fn cycle_discards_stale_reviews_and_stops_on_shutdown_or_pause() {
    mounted(|app, _| {
        let mut st = app.read();
        st["live"] = json!(true);
        st["shows"] = json!({"a":anime(),"b":anime()});
        for action in ["stop", "pause", "edit", "status", "other"] {
            app.commit(&st).unwrap();
            app.stopping.store(false, Ordering::Relaxed);
            let copy = app.clone();
            with_http(
                move |req| {
                    if req.url().path() != "/feed" {
                        return reply(json!([]));
                    }
                    let mut st = copy.read();
                    match action {
                        "stop" => copy.stopping.store(true, Ordering::Relaxed),
                        "pause" => st["live"] = json!(false),
                        "edit" => st["shows"]["a"]["title"] = json!("edited"),
                        "status" => st["status"]["a"] = json!({"reason":"changed"}),
                        "other" => st["shows"]["b"]["title"] = json!("edited"),
                        _ => unreachable!(),
                    }
                    copy.commit(&st)?;
                    raw("<rss><channel/></rss>")
                },
                || app.cycle().unwrap(),
            );
            let saved = app.read();
            assert_eq!(saved["status"]["a"]["at"].is_number(), action == "other");
            assert_eq!(
                saved["status"]["b"]["at"].is_number(),
                matches!(action, "edit" | "status")
            );
        }
    })
}

#[test]
fn gap_backfill_preserves_regular_schedule_and_refuses_incomplete_pack() {
    mounted(|app, _| {
        let mut st = app.read();
        st["live"] = json!(true);
        let mut v = anime();
        v["total"] = json!(3);
        let stamp = now() - 120;
        st["shows"]["s"] = v;
        st["status"]["s"] = json!({"backfillPending":true,"at":stamp,"gaps":[1]});
        app.commit(&st).unwrap();
        with_http(
            |req| match req.url().path() {
                "/feed" => raw(rss(&[(1, "Show 1", HASH), (2, "Show 2", SECOND)])),
                "/api/v2/torrents/info" => reply(json!([])),
                "/api/v2/torrents/add" => raw("Fails."),
                path => panic!("{path}"),
            },
            || app.cycle().unwrap(),
        );
        let saved = app.read();
        assert_eq!(saved["status"]["s"]["at"], stamp);
        assert!(num(&saved["status"]["s"]["backfillAt"]) >= stamp);
        assert_eq!(saved["status"]["s"]["errors"], json!(["下载器拒绝任务"]));
        let jobs = saved["jobs"].as_object().unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs.values().next().unwrap()["n"], 1);

        let mut show = packs::show();
        show["enabled"] = json!(true);
        st["shows"]["s"] = show;
        app.commit(&st).unwrap();
        season_results("all", || app.cycle().unwrap());
        assert!(app.read()["jobs"].as_object().unwrap().is_empty());
        assert_eq!(app.read()["status"]["s"]["selected"], true);
    })
}

#[test]
fn metadata_renews_one_copy_of_a_sequel_and_retains_fresh_episode_data() {
    mounted(|app, _| {
        let mut st = app.read();
        let mut v = anime();
        merge(&mut v, json!({"renew":true,"bgm":1}));
        st["live"] = json!(true);
        st["shows"]["s"] = v;
        st["status"]["s"] = json!({"gaps":[1],"at":now()-1000});
        app.commit(&st).unwrap();
        with_http(
            |req| match req.url().path() {
                "/api/v2/torrents/info" => reply(json!([])),
                "/feed" => raw("<rss><channel/></rss>"),
                "/v0/subjects/1" => {
                    reply(json!({"eps":2,"images":{"common":"https://img.invalid/a"}}))
                }
                "/v0/episodes" => reply(json!({"data":[{"sort":1,"airdate":"2020-01-01"}]})),
                "/v0/subjects/1/subjects" => reply(
                    json!([{"id":2,"type":2,"relation":"续集"},{"id":2,"type":2,"relation":"续集"}]),
                ),
                "/v0/subjects/2" => reply(json!({"platform":"TV"})),
                path => panic!("{path}"),
            },
            || app.cycle().unwrap(),
        );
        let saved = app.read();
        assert_eq!(saved["status"]["s"]["aired"], json!([1]));
        assert_eq!(saved["shows"]["s"]["total"], 2);
        assert_eq!(saved["shows"].as_object().unwrap().len(), 2);
        assert!(s(&saved["events"][0]["text"]).contains("已续订下一季"));
    })
}

#[test]
fn final_submission_rechecks_capacity_jobs_history_and_local_files() {
    mounted(|app, base| {
        let qb = Qb::connect(1).unwrap();
        let mut base_state = app.read();
        base_state["shows"]["s"] = anime();
        for reason in [
            "stop",
            "full",
            "disabled",
            "errors",
            "history",
            "busy",
            "occupied",
            "pack",
            "present_pack",
            "present",
            "upgrade",
        ] {
            let mut st = base_state.clone();
            let mut row = json!({"url":format!("magnet:?xt=urn:btih:{HASH}"),"n":1});
            if matches!(reason, "history" | "busy" | "pack" | "present_pack") {
                row["_pack"] = json!({});
            }
            app.stopping.store(reason == "stop", Ordering::Relaxed);
            match reason {
                "full" => {
                    for i in 0..5 {
                        st["jobs"][i.to_string()] = json!({"at":now()});
                    }
                }
                "disabled" => st["shows"]["s"]["enabled"] = json!(false),
                "errors" => {
                    st["shows"]["s"] = movie();
                    st["status"]["s"]["errors"] = json!(["existing"]);
                }
                "history" => st["history"]["s"]["2"] = json!({}),
                "busy" => st["jobs"]["busy"] = json!({"n":2,"key":"s"}),
                "occupied" => st["jobs"]["busy"] = json!({"n":1,"key":"s"}),
                "present_pack" => local_episode(base, 1),
                "upgrade" => st["shows"]["s"]["upgrade"] = json!(true),
                _ => {}
            }
            let v = st["shows"]["s"].clone();
            let before = st.clone();
            with_http(
                move |_| {
                    assert_eq!(reason, "upgrade");
                    raw("Ok.")
                },
                || {
                    app.submit_picks(&qb, &mut st, "s", &v, BTreeMap::from([(1, row)]), &[])
                        .unwrap()
                },
            );
            match reason {
                "pack" => assert!(st["status"]["s"]["errors"][0].is_string()),
                "upgrade" => assert_eq!(st["jobs"].as_object().unwrap().len(), 1),
                _ => assert_eq!(st, before, "{reason}"),
            }
        }
    })
}

#[test]
fn private_mode_refreshes_private_rules_without_publishing_their_errors() {
    mounted(|_, base| {
        let (app, _rx) =
            Acquisition::open(base.join("private"), "test".into(), false, true).unwrap();
        let mut st = app.read();
        st["live"] = json!(true);
        st["people"]["p"] =
            json!({"kind":"av","enabled":true,"role":"actress","ref":"javdb:star1","seen":[]});
        app.commit(&st).unwrap();
        with_http(
            |req| {
                if req.url().path() == "/api/v2/torrents/info" {
                    reply(json!([]))
                } else {
                    Err("private provider failure")
                }
            },
            || app.cycle().unwrap(),
        );
        let saved = app.read();
        assert!(num(&saved["people"]["p"]["at"]) > 0);
        assert!(saved["events"].as_array().unwrap().is_empty());
    })
}

#[test]
fn public_download_falls_back_only_on_explicit_refusal_and_keeps_one_owner() {
    for outcome in ["confirmed", "failed", "timeout", "offline"] {
        mounted(|service, root| {
            let stage = root.join("xl");
            fs::create_dir(&stage).unwrap();
            fs::write(stage.join(".media-subscriptions-root"), []).unwrap();
            let mut st = service.read();
            st["live"] = json!(true);
            st["shows"]["k"] = json!({"kind":"movie","title":"Test","enabled":true});
            let job = json!({"n":1,"url":format!("magnet:?xt=urn:btih:{HASH}")});
            let path = stage.clone();
            let qb = if outcome == "offline" {
                with_env(&[("QB_URL", "")], || Qb::poll().0)
            } else {
                Qb::connect(1).unwrap()
            };
            let disk = root.join("state");
            let mut polls = 0;
            with_env(
                &[
                    ("XUNLEI_PRIMARY", "1"),
                    ("XUNLEI_API_KEY", "key"),
                    ("XUNLEI_STAGE", stage.to_str().unwrap()),
                ],
                || {
                    with_http(
                        move |req| {
                            let saved = || {
                                let data: Value =
                                    serde_json::from_slice(&fs::read(&disk).unwrap()).unwrap();
                                data["jobs"]
                                    .as_object()
                                    .unwrap()
                                    .values()
                                    .next()
                                    .unwrap()
                                    .clone()
                            };
                            match (req.method().as_str(), req.url().path()) {
                                ("GET", "/v1/device") => {
                                    reply(json!({"online":true,"logged_in":true}))
                                }
                                ("POST", "/v1/resources/resolve") => reply(
                                    json!({"complete":true,"url":format!("magnet:?xt=urn:btih:{HASH}"),"resources":[{"name":"Test.mkv","file_index":3,"size_bytes":1000},{"name":"PV.mp4","file_index":0,"size_bytes":10}]}),
                                ),
                                ("GET", "/v1/directories") => reply(
                                    json!({"directories":[{"id":"data","display_path":"/data","writable":true},{"id":"root","display_path":"/downloads","writable":true},{"id":"tmp","display_path":"/tmp","writable":true}]}),
                                ),
                                ("POST", "/v1/directories") => {
                                    let body: Value = serde_json::from_slice(
                                        req.body().unwrap().as_bytes().unwrap(),
                                    )
                                    .unwrap();
                                    fs::create_dir(path.join(s(&body["name"]))).unwrap();
                                    reply(
                                        json!({"operation":{"status":"confirmed","result":{"name":body["name"],"id":"dest"}}}),
                                    )
                                }
                                ("POST", "/v1/tasks") => {
                                    let payload: Value = serde_json::from_slice(
                                        req.body().unwrap().as_bytes().unwrap(),
                                    )
                                    .unwrap();
                                    assert_eq!(payload["file_indices"], json!([3]));
                                    assert_eq!(saved()["_xl"]["digest"], HASH);
                                    if outcome == "timeout" {
                                        return Err("timeout");
                                    }
                                    reply(
                                        json!({"operation":{"status":if outcome=="offline"{"failed"}else{outcome},"result":{"id":"task"}}}),
                                    )
                                }
                                ("POST", "/api/v2/torrents/add") => {
                                    assert_eq!(outcome, "failed");
                                    assert!(saved()["_xl"].is_null());
                                    raw("Ok.")
                                }
                                ("GET", "/v1/tasks/task") => {
                                    polls += 1;
                                    if polls == 1 {
                                        return Err("timeout");
                                    }
                                    reply(
                                        json!({"id":"task","destination_id":"dest","status":if polls==2{"error"}else{"running"},"progress":65,"url":format!("magnet:?xt=urn:btih:{HASH}")}),
                                    )
                                }
                                ("POST", "/v1/tasks/task/pause") => {
                                    reply(json!({"operation":{"status":"confirmed"}}))
                                }
                                _ => panic!("unexpected request {:?}", req.url()),
                            }
                        },
                        || {
                            if outcome == "offline" {
                                let show = st["shows"]["k"].clone();
                                service
                                    .submit_picks(
                                        &qb,
                                        &mut st,
                                        "k",
                                        &show,
                                        BTreeMap::from([(1, job)]),
                                        &[],
                                    )
                                    .unwrap();
                                assert_eq!(
                                    st["status"]["k"]["errors"][0],
                                    "迅雷拒绝任务，等待可用下载器"
                                );
                                assert!(num(&st["status"]["k"]["retryAt"]) >= now());
                                assert_eq!(service.read()["jobs"], json!({}));
                                return;
                            }
                            let result = qb.submit(&service, &mut st, "k", job, &[]);
                            assert_eq!(result.is_err(), outcome == "timeout");
                            let tag = st["jobs"]
                                .as_object()
                                .unwrap()
                                .keys()
                                .next()
                                .unwrap()
                                .clone();
                            assert_eq!(
                                service.read()["jobs"][&tag]["_xl"].is_object(),
                                outcome != "failed"
                            );
                            if outcome == "confirmed" {
                                crate::recovery::tick(&service, &qb, &[]).unwrap();
                                advance(&service, &qb, &mut st, &tag, &[]).unwrap();
                                assert_eq!(st["jobs"][&tag]["state"], "等待下载器");
                                assert_eq!(
                                    advance(&service, &qb, &mut st, &tag, &[]),
                                    Err("迅雷下载失败，请核对任务")
                                );
                                advance(&service, &qb, &mut st, &tag, &[]).unwrap();
                                assert_eq!(st["jobs"][&tag]["progress"], 0.65);
                                crate::downloads::control(&mut st, "stop", &tag).unwrap();
                                assert_eq!(st["jobs"][&tag]["_manual"], true);
                            }
                        },
                    )
                },
            );
        });
    }
}

#[test]
fn absolute_airing_numbers_and_old_gaps_use_season_inventory_exactly_once() {
    let mut show = anime();
    show["feeds"][0]["offset"] = json!(-27);
    let tmp = tempfile::tempdir().unwrap();
    let app = service(&tmp, true, false);
    let feed = rss(&[(51, "Show 1080p", HASH)]);
    with_http(
        move |_| raw(feed.clone()),
        || {
            let result = review(&app, &app.read(), "s", &show).unwrap();
            assert_eq!(result.info["gapOffset"], -27);
            assert_eq!(result.info["gaps"], json!([24]));
        },
    );
    let raw: Vec<_> = (40..=51).collect();
    let previous = json!({"aired":raw,"gaps":raw});
    let expected = expected_episodes(&show, &previous, 24, 5000);
    assert!(expected.iter().copied().eq(1..=24));
    assert!(
        expected
            .into_iter()
            .filter(|n| *n > 24 || *n == 19)
            .eq([19])
    );
    let cached = json!({"aired":[40,41],"gaps":[5,14],"gapOffset":-27});
    assert!(
        expected_episodes(&show, &cached, 0, 5000)
            .into_iter()
            .eq([5, 13, 14])
    );
    show["feeds"][0]["offset"] = json!(12);
    assert!(
        expected_episodes(&show, &json!({"aired":[0,1,2,3,5001]}), 0, 14)
            .into_iter()
            .eq([13, 14])
    );
    assert!(expected_episodes(&show, &cached, 0, 24).is_empty());
}

#[test]
fn paused_jobs_wait_for_metadata_and_record_the_selected_paths() {
    mounted(|app, _| {
        let mut st = initial(&app);
        st["jobs"]["j"]["_selectFeature"] = json!({"kind":"anime","season":1});
        let qb = Qb::connect(1).unwrap();
        for ready in [false, true] {
            with_http(
                move |req| match req.url().path() {
                    "/api/v2/torrents/info" => reply(json!([local_task("j", HASH, "stoppedDL")])),
                    "/api/v2/torrents/files" if ready => {
                        reply(json!([{"name":"Show.S01E01.mkv","priority":1,"size":100,"index":0}]))
                    }
                    "/api/v2/torrents/files" => reply(json!([])),
                    "/api/v2/torrents/start" if ready => raw(""),
                    path => panic!("{path}"),
                },
                || {
                    advance(
                        &app,
                        &qb,
                        &mut st,
                        "j",
                        &[local_task("j", HASH, "stoppedDL")],
                    )
                    .unwrap()
                },
            );
            assert_eq!(st["jobs"]["j"]["_wanted"].is_array(), ready);
        }
    });
}

#[test]
fn prefers_available_4k_even_without_chinese_subtitles() {
    let raw = json!({"title":"Show 2160p RAW","score":1,"seeders":2});
    let translated = json!({"title":"Show 1080p CHS","score":70_000_000_000i64,"seeders":50});
    let stalled = json!({"title":"Show 2160p","score":1,"seeders":0});
    assert!(super::priority(&raw, true) > super::priority(&translated, true));
    assert!(super::priority(&translated, true) > super::priority(&stalled, true));
}

#[test]
fn delivers_the_first_episode_while_a_preallocated_sibling_is_still_downloading() {
    mounted(|app, base| {
        let qb = Qb::connect(1).unwrap();
        let mut show = packs::show();
        show["enabled"] = json!(true);
        let r = season_results("all", || review(&app, &app.read(), "s", &show).unwrap());
        let mut job = r.picks[&1].clone();
        let hash = job["_pack"]["digest"].clone();
        merge(&mut job, json!({"tag":"j","key":"s","hash":hash}));
        let mut st = app.read();
        st["shows"]["s"] = show;
        st["status"]["s"] = r.info;
        st["jobs"]["j"] = job.clone();
        let dir = base.join("STAGE/j/Season");
        fs::create_dir_all(&dir).unwrap();
        let mut list = vec![];
        for (name, size) in job["_pack"]["sizes"].as_object().unwrap() {
            File::create(dir.join(name))
                .unwrap()
                .set_len(size.as_u64().unwrap())
                .unwrap();
            list.push(json!({"name":format!("Season/{name}"),"size":size,"priority":1,"progress":if name.ends_with("mkv"){1.0}else{0.7}}));
        }
        probe_stub(base);
        let mut task = local_task("j", s(&hash), "downloading");
        task["progress"] = json!(0.85);
        with_env(&[("TEST_MEDIA_PATH", base.to_str().unwrap())], || {
            with_http(
                move |_| reply(json!(list)),
                || {
                    advance(&app, &qb, &mut st, "j", std::slice::from_ref(&task)).unwrap();
                    st = app.read();
                    assert!(st["history"]["s"]["1"]["path"].is_string());
                    assert!(st["history"]["s"]["2"].is_null());
                    assert!(st["_quality"]["cleanup"]["j"].is_null());
                    advance(&app, &qb, &mut st, "j", std::slice::from_ref(&task)).unwrap();
                    assert_eq!(st["jobs"]["j"]["state"], "downloading");
                },
            );
            let mut done = completed();
            done["hash"] = hash;
            advance(&app, &qb, &mut st, "j", &[done]).unwrap();
            assert_eq!(st["status"]["s"]["finished"], true);
            assert_eq!(st["jobs"].as_object().unwrap().len(), 2);
        });
    });
}

#[test]
fn resumes_early_owner_receipts_and_defers_cleanup_until_the_last_report() {
    mounted(|app, base| {
        let qb = Qb::connect(1).unwrap();
        let mut show = packs::show();
        show["enabled"] = json!(true);
        let r = season_results("all", || review(&app, &app.read(), "s", &show).unwrap());
        let mut job = r.picks[&1].clone();
        let hash = job["_pack"]["digest"].clone();
        merge(&mut job, json!({"tag":"j","key":"s","hash":hash}));
        let mut st = app.read();
        st["shows"]["s"] = show;
        st["shows"]["s"]["skip"] = json!([]);
        st["status"]["s"] = r.info;
        st["jobs"]["j"] = job.clone();
        let dir = base.join("STAGE/j/Season");
        fs::create_dir_all(&dir).unwrap();
        let mut list = vec![];
        for (name, size) in job["_pack"]["sizes"].as_object().unwrap() {
            File::create(dir.join(name))
                .unwrap()
                .set_len(size.as_u64().unwrap())
                .unwrap();
            list.push(
                json!({"name":format!("Season/{name}"),"size":size,"priority":1,"progress":1}),
            );
        }
        let mut done = completed();
        done["hash"] = hash.clone();
        let run =
            |st: &mut Value, task: &Value| advance(&app, &qb, st, "j", std::slice::from_ref(task));
        let mut manual = st.clone();
        manual["jobs"]["j"]["_manual"] = json!(true);
        run(&mut manual, &done).unwrap();
        assert!(manual["history"]["s"].is_null());
        for (path, value) in [
            ("/shows/s/skip", json!([2])),
            ("/status/s/aired", json!([1])),
        ] {
            let mut bad = st.clone();
            *bad.pointer_mut(path).unwrap() = value;
            assert!(run(&mut bad, &done).is_err());
        }
        for patch in [json!({}), json!({"path":"wrong"}), json!({"path":"first"})] {
            let mut bad = st.clone();
            bad["history"]["s"]["1"] = json!({"path":"first"});
            merge(&mut bad["jobs"]["j"], patch);
            assert_eq!(run(&mut bad, &done), Err("整季交付回执不匹配"));
        }
        let mut failed = st.clone();
        fs::remove_file(dir.join("12.3.Some.Name.S02EP02.mp4")).unwrap();
        assert!(run(&mut failed, &done).is_err());
        File::create(dir.join("12.3.Some.Name.S02EP02.mp4"))
            .unwrap()
            .set_len(1048576)
            .unwrap();
        st["history"]["s"]["1"] = json!({"path":"first"});
        st["status"]["s"]["have"] = json!([1]);
        merge(&mut st["jobs"]["j"], json!({"path":"first","_copies":[]}));
        let mut unusable = st.clone();
        tool(base, "ffprobe", "exit 1");
        unusable["jobs"]["j"]["_deliveryRetries"] = json!(2);
        with_env(&[("TEST_MEDIA_PATH", base.to_str().unwrap())], || {
            assert_eq!(run(&mut unusable, &done), Err("正片无法解析"));
        });
        assert!(unusable["jobs"]["j"]["_rejected"].is_null());
        // An XL error can arrive between saving an episode and resuming the owner.
        // Preserve that receipt and only recover the missing episode.
        let mut queued = st.clone();
        run(&mut queued, &local_task("j", s(&hash), "queuedDL")).unwrap();
        assert_eq!(queued["jobs"]["j"]["n"], 1);
        let tag = "af-0123456789abcdef0123456789abcdef";
        let mut xl = st.clone();
        let mut owner = xl["jobs"]["j"].take();
        let digest = s(&hash).to_owned();
        merge(
            &mut owner,
            json!({"kind":"series","tag":tag,"_expected":digest,"url":format!("https://share.xfsub.org/torrent/2025/01/01/{digest}.torrent"),"_xl":{"id":"task1","dest":"dest","digest":digest}}),
        );
        xl["jobs"] = json!({tag:owner});
        let stage = base.join("xl");
        fs::create_dir(&stage).unwrap();
        fs::write(stage.join(".media-subscriptions-root"), []).unwrap();
        with_env(
            &[
                ("XUNLEI_STAGE", stage.to_str().unwrap()),
                ("XUNLEI_API_KEY", "test"),
            ],
            || {
                let mut paused = true;
                with_http(
                    move |_| {
                        let status = if paused { "paused" } else { "error" };
                        paused = false;
                        reply(
                            json!({"id":"task1","destination_id":"dest","status":status,"progress":91,"speed_bytes_per_second":0,"url":format!("magnet:?xt=urn:btih:{digest}")}),
                        )
                    },
                    || {
                        advance(&app, &qb, &mut xl, tag, &[]).unwrap();
                        assert_eq!(xl["jobs"][tag]["state"], "pausedDL");
                        assert_eq!(xl["jobs"][tag]["n"], 1);
                        assert_eq!(
                            advance(&app, &qb, &mut xl, tag, &[]),
                            Err(crate::xunlei::DOWNLOAD_FAILED)
                        );
                        assert_eq!(xl["jobs"][tag]["n"], 2);
                        assert_eq!(xl["history"]["s"]["1"]["path"], "first");
                    },
                )
            },
        );
        probe_stub(base);
        with_env(&[("TEST_MEDIA_PATH", base.to_str().unwrap())], || {
            with_http(
                move |_| reply(json!(list)),
                || {
                    let task = local_task("j", s(&hash), "downloading");
                    run(&mut st, &task).unwrap();
                    st = app.read();
                    assert_eq!(st["jobs"]["j"]["n"], 2);
                    assert_eq!(st["status"]["s"]["have"], json!([1, 2]));
                    assert_ne!(st["jobs"]["j"]["state"], "完成");
                    run(&mut st, &task).unwrap();
                    run(&mut st, &done).unwrap();
                    assert_eq!(st["jobs"]["j"]["state"], "完成");
                    assert_eq!(st["jobs"].as_object().unwrap().len(), 2);
                },
            );
        });
    });
}

#[test]
fn unavailable_qb_and_anime_root_do_not_block_xunlei_receipts() {
    mounted(|service, _| {
        let mut st = service.read();
        st["live"] = json!(true);
        st["shows"]["m"] = movie();
        st["status"]["m"]["at"] = json!(now());
        let tag = format!("af-{}", "a".repeat(32));
        let url = format!("magnet:?xt=urn:btih:{HASH}");
        st["jobs"][&tag] = json!({"tag":tag,"kind":"movie","key":"m","n":1,"_expected":HASH,"url":url,
          "_xl":{"id":"task","digest":HASH,"dest":"d"}});
        st["jobs"]["other"] = json!({"tag":"other","key":"m","state":"queuedDL","n":2});
        service.commit(&st).unwrap();
        with_env(
            &[
                ("LIBRARY", "/missing"),
                ("STAGE", "/missing"),
                ("XUNLEI_API_KEY", "01234567890123456789012345678901"),
            ],
            || {
                assert!(crate::delivery::guard("movie").is_ok());
                with_http(
                    move |req| match req.url().path() {
                        "/api/v2/torrents/info" => Err("offline"),
                        "/v1/tasks/task" => reply(
                            json!({"id":"task","destination_id":"d","url":url,"status":"running","progress":75,"speed_bytes_per_second":1000}),
                        ),
                        other => panic!("{other}"),
                    },
                    || service.cycle().unwrap(),
                );
            },
        );
        let after = service.read();
        assert_eq!(
            after["jobs"][&tag]["progress"], 0.75,
            "{}",
            after["jobs"][&tag]
        );
        assert_eq!(after["jobs"]["other"], st["jobs"]["other"]);
    });
}

#[test]
fn rejects_invalid_audio_and_persists_exclusion_before_requesting_another_release() {
    mounted(|app, base| {
        let mut st = initial(&app);
        st["jobs"]["j"]["_expected"] = json!(HASH);
        st["jobs"]["j"]["url"] = json!(format!("magnet:?xt=urn:btih:{HASH}"));
        let path = base.join("STAGE/j");
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("Show S01E01.mkv"), b"video").unwrap();
        tool(
            base,
            "ffprobe",
            r#"echo '{"format":{"duration":"600"},"streams":[{"codec_type":"video","width":1920,"height":1080}]}'"#,
        );
        app.commit(&st).unwrap();
        with_env(&[("TEST_MEDIA_PATH", base.to_str().unwrap())], || {
            with_http(|_| reply(json!([completed()])), || app.poll().unwrap());
        });
        let saved: Value = serde_json::from_slice(&fs::read(&app.path).unwrap()).unwrap();
        assert_eq!(
            saved["jobs"]["j"]["_rejected"], true,
            "{}",
            saved["jobs"]["j"]
        );
        assert!(saved["status"]["s"]["retryAt"].is_number());
        assert!(crate::downloads::rejected(
            &saved,
            "s",
            1,
            "other",
            Some(HASH)
        ));
        assert!(!crate::downloads::rejected(
            &saved,
            "s",
            2,
            "other",
            Some(HASH)
        ));
        with_http(
            |_| {
                raw(rss(&[
                    (1, "Show 1 2160p", HASH),
                    (1, "Show 1 1080p", SECOND),
                ]))
            },
            || {
                let r = review(&app, &saved, "s", &anime()).unwrap();
                assert!(s(&r.picks[&1]["url"]).contains(SECOND));
            },
        );
        assert!(path.join("Show S01E01.mkv").exists());
    });
}

#[test]
fn a_missing_file_reopens_demand_but_an_offline_mount_does_not() {
    mounted(|app, base| {
        let mut st = app.read();
        let path = base.join("MOVIE_LIBRARY/custom-name.mkv");
        fs::write(&path, b"file").unwrap();
        st["history"]["s"]["1"] = json!({"path":path});
        assert_eq!(
            review(&app, &st, "s", &movie()).unwrap().info["available"],
            true
        );
        fs::remove_file(path).unwrap();
        with_env(&[("MYMEDIA_TEST_GATEWAY", "1")], || {
            let r = review(&app, &st, "s", &movie()).unwrap();
            assert!(!r.picks.is_empty());
            assert_eq!(r.info["available"], false);
        });
        st["history"]["s"]["invalid"] = json!({});
        fs::write(base.join("MOVIE_LIBRARY/Test (2025).mkv"), b"file").unwrap();
        assert_eq!(
            review(&app, &st, "s", &movie()).unwrap().info["available"],
            true
        );
        fs::remove_file(base.join("MOVIE_LIBRARY/.media-subscriptions-root")).unwrap();
        assert!(review(&app, &st, "s", &movie()).is_err());
    });
}

#[test]
fn prepares_only_selected_work_and_rechecks_pause_before_committing_metadata() {
    mounted(|service, _| {
        let mut st = service.read();
        st["live"] = json!(true);
        st["shows"]["s"] = anime();
        service.commit(&st).unwrap();
        with_http(
            |req| match req.url().path() {
                "/api/v2/torrents/info" => reply(json!([])),
                "/feed" => raw(rss(&[(1, "Show 1 1080p", HASH)])),
                "/api/v2/torrents/add" => raw("Ok."),
                path => panic!("{path}"),
            },
            || {
                let round = service.poll().unwrap().unwrap();
                let mut pending = None;
                service
                    .discover_due(|offer| {
                        pending = Some(offer);
                        Ok(())
                    })
                    .unwrap();
                let offer = pending.unwrap();
                assert_eq!(offer.resources().count(), 1);
                assert_eq!(offer.work()["title"], "Show");
                let mut before = service.read();
                assert!(before["_metadata"].is_null());
                before["live"] = json!(false);
                service.commit(&before).unwrap();
                service
                    .submit(&round, offer, Some(json!({"title":"stale"})))
                    .unwrap();
                assert_eq!(service.read(), before);
                service.commit(&st).unwrap();
                service
                    .discover_due(|offer| {
                        service.submit(&round, offer, Some(json!({"title":"Show"})))
                    })
                    .unwrap();
                assert_eq!(service.read()["_metadata"]["s"]["title"], "Show");
            },
        );
    });
}

#[test]
fn invalid_container_is_rechecked_before_reselection_and_manual_pause_is_respected() {
    mounted(|app, base| {
        let mut st = initial(&app);
        let path = base.join("STAGE/j");
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("Show S01E01.mkv"), b"video").unwrap();
        tool(base, "ffprobe", "exit 1");
        with_env(&[("TEST_MEDIA_PATH", base.to_str().unwrap())], || {
            let qb = Qb::connect(1).unwrap();
            for expected in 1..=2 {
                advance(&app, &qb, &mut st, "j", &[completed()]).unwrap();
                assert_eq!(st["jobs"]["j"]["_deliveryRetries"], expected);
            }
            for field in ["skip", "locked"] {
                st["shows"]["s"][field] = json!([1]);
                assert!(advance(&app, &qb, &mut st, "j", &[completed()]).is_err());
                st["shows"]["s"][field] = json!([]);
            }
            st["jobs"]["j"]["_manual"] = json!(true);
            advance(&app, &qb, &mut st, "j", &[completed()]).unwrap();
            assert!(st["jobs"]["j"]["_rejected"].is_null());
            st["jobs"]["j"]["_manual"] = json!(false);
            advance(&app, &qb, &mut st, "j", &[completed()]).unwrap();
            assert_eq!(st["jobs"]["j"]["_rejected"], true);
        });
    });
}

#[test]
fn host_checks_relocated_receipts_and_only_requeues_verified_losses() {
    mounted(|_, root| {
        let (service, _) =
            Acquisition::hosted(root.join("host.json"), |r| Ok(r["moved"] == true)).unwrap();
        let mut st = service.read();
        st["live"] = json!(true);
        st["shows"]["s"] = movie();
        st["shows"]["a"] = json!({"kind":"av"});
        st["_metadata"]["s"] = json!({"summary":"stored"});
        st["history"]["s"]["1"] =
            json!({"path":root.join("MOVIE_LIBRARY/missing.mkv"),"moved":true});
        service.commit(&st).unwrap();
        assert_eq!(
            service.saved_details(&movie()).unwrap()["summary"],
            "stored"
        );
        assert!(service.saved_details(&anime()).is_none());
        service.discover_due(|_| panic!("already moved")).unwrap();
        assert_eq!(service.read()["status"]["s"]["finished"], true);
        st["history"]["s"]["1"]["moved"] = json!(false);
        let mut pending = st.clone();
        pending["jobs"]["j"] = json!({"key":"s","n":1,"state":"下载中"});
        service.commit(&pending).unwrap();
        with_env(&[("MYMEDIA_TEST_GATEWAY", "1")], || {
            service.discover_due(|_| panic!("in flight")).unwrap();
        });
        assert!(service.read()["history"]["s"]["1"].is_object());
        service.commit(&st).unwrap();
        let mut requested = 0;
        with_env(&[("MYMEDIA_TEST_GATEWAY", "1")], || {
            service
                .discover_due(|_| {
                    requested += 1;
                    Ok(())
                })
                .unwrap()
        });
        assert_eq!(requested, 1);
        assert!(service.read()["_lost"]["s"]["1"]["path"].is_string());
        assert!(service.read()["history"]["s"]["1"].is_null());
        service.shutdown();
        assert!(service.stopping());
    });
}

#[test]
fn offline_downloader_defers_work_without_creating_a_job_or_persisting_metadata() {
    assert!(!crate::compat::worker_enabled(true));
    assert!(!crate::compat::worker_enabled(false));
    with_env(&[("XUNLEI_PRIMARY", "1")], || {
        assert!(crate::compat::worker_enabled(false))
    });
    crate::compat::report_cycle(Err("offline"));
    mounted(|app, base| {
        let mut st = app.read();
        app.discover_due(|_| panic!()).unwrap();
        st["live"] = json!(true);
        st["shows"]["s"] = anime();
        app.commit(&st).unwrap();
        with_env(&[("QB_URL", "")], || {
            let round = app.poll().unwrap().unwrap();
            let mut offer = None;
            with_http(
                |_| raw(rss(&[(1, "Show 1 1080p", HASH)])),
                || {
                    app.discover_due(|value| {
                        offer = Some(value);
                        Ok(())
                    })
                    .unwrap()
                },
            );
            app.submit(&round, offer.unwrap(), Some(json!({"title":"Show"})))
                .unwrap();
            let saved = app.read();
            assert!(saved["_metadata"].is_null());
            assert!(saved["jobs"].as_object().unwrap().is_empty());
            assert!(num(&saved["status"]["s"]["retryAt"]) >= now());
            let view = app.snapshot(&json!({}));
            assert!(s(&view["items"][0]["hint"]).contains("等待可用下载器"));
            let mut updated = saved.clone();
            updated["status"]["s"]["retryAt"] = json!(now());
            app.commit(&updated).unwrap();
            with_http(
                |_| raw(rss(&[(1, "Show 1 1080p", HASH)])),
                || {
                    app.discover_due(|offer| {
                        fs::remove_file(base.join("LIBRARY/.media-subscriptions-root")).unwrap();
                        app.submit(&round, offer, None)
                    })
                    .unwrap()
                },
            );
            assert_eq!(
                app.read()["status"]["s"]["errors"][0],
                "挂载标记缺失或目录无效"
            );
        });
    });
}

#[test]
fn receipts_validate_relative_mount_identity_and_file_type() {
    mounted(|_, base| {
        let root = base.join("MOVIE_LIBRARY");
        let path = root.join("movie.mkv");
        let check = |r: Value| crate::delivery::present("movie", &r);
        assert!(check(json!({"path":"/unrelated/file.mkv"})).is_err());
        assert!(check(json!({"path":root.join("../wrong")})).is_err());
        fs::write(&path, b"").unwrap();
        assert!(check(json!({"path":path})).is_err());
        fs::write(&path, b"film").unwrap();
        let data = crate::delivery::identity(&path).unwrap();
        let receipt = json!({"path":"/old/movie.mkv","_organized":"movie.mkv","identity":[data[1],data[2],data[3]]});
        assert_eq!(check(receipt.clone()), Ok(true));
        fs::write(&path, b"replacement").unwrap();
        assert_eq!(check(receipt), Ok(false));
        assert!(check(json!({"path":root.join(".")})).is_err());
        assert!(check(json!({"path":root.join("a".repeat(512))})).is_err());
    });
}

#[test]
fn missing_anime_yields_only_the_slowest_verified_upgrade_after_validation() {
    mounted(|app, base| {
        let mut st = initial(&app);
        st["jobs"] = json!({});
        st["shows"]["s"]["upgrade"] = json!(true);
        let mut tasks = Vec::new();
        for n in 1..=5 {
            let tag = format!("upgrade-{n:032x}");
            let hash = format!("{n:040x}");
            let key = format!("movie-{n}");
            st["_upgrades"][&key] =
                json!({"movieId":key,"tag":tag,"_expected":hash,"state":"下载中","at":now()});
            st["_upgrades"][format!("xl-{n}")] = json!({"_xl":{}});
            let mut t = local_task(&tag, &hash, "downloading");
            t["dlspeed"] = json!(5 - n);
            tasks.push(t);
        }
        st["_quality"]["manual"]["movie-5"] = json!("Requested upgrade");
        app.commit(&st).unwrap();
        let qb = Qb::connect(1).unwrap();
        let show = st["shows"]["s"].clone();
        let pick = |n, hash: &str| json!({"n":n,"url":format!("magnet:?xt=urn:btih:{hash}")});
        with_http(
            |_| panic!("no valid missing episode to start"),
            || {
                app.submit_picks(&qb, &mut st, "s", &show, BTreeMap::new(), &tasks)
                    .unwrap();
                {
                    let _busy = app.transfers.lock().unwrap();
                    let valid = BTreeMap::from([(2, pick(2, SECOND))]);
                    app.submit_picks(&qb, &mut st, "s", &show, valid, &tasks)
                        .unwrap();
                    assert!(app.read()["status"]["s"]["retryAt"].is_number());
                }
                let duplicate = BTreeMap::from([(1, pick(1, &format!("{:040x}", 1)))]);
                app.submit_picks(&qb, &mut st, "s", &show, duplicate, &tasks)
                    .unwrap();
                assert_eq!(st["status"]["s"]["errors"][0], crate::downloads::DUPLICATE);
                assert!(app.read()["_upgrades"]["movie-5"]["_resuming"].is_null());
            },
        );
        local_episode(base, 1);
        let mut fresh = tasks.clone();
        let owner = app.clone();
        let mut stopped = 0;
        with_http(
            move |req| {
                let _writer = owner.writer.try_lock().unwrap();
                match req.url().path() {
                    "/api/v2/torrents/info" => reply(json!(fresh)),
                    "/api/v2/torrents/stop" => {
                        assert!(stopped < 2);
                        let index = 5 - stopped;
                        assert_eq!(
                            owner.read()["_upgrades"][format!("movie-{index}")]["_resuming"],
                            true
                        );
                        let body =
                            std::str::from_utf8(req.body().unwrap().as_bytes().unwrap()).unwrap();
                        assert!(body.contains(&format!("hashes={index:040x}")));
                        assert!(body.contains("deleteFiles=false"));
                        fresh[index - 1]["state"] = json!("stoppedDL");
                        stopped += 1;
                        raw("Ok.")
                    }
                    "/api/v2/torrents/add" => {
                        let saved = owner.read();
                        assert!(
                            saved["_upgrades"][format!("movie-{}", 6 - stopped)]["_parkedUntil"]
                                .is_number()
                        );
                        let jobs = saved["jobs"].as_object().unwrap();
                        assert_eq!(jobs.len(), stopped);
                        let added = jobs.values().find(|j| j["state"] == "提交中").unwrap();
                        assert_eq!(added["n"], stopped + 1);
                        assert_eq!(added["_expected"], if stopped == 1 { SECOND } else { HASH });
                        raw("Ok.")
                    }
                    other => panic!("{other}"),
                }
            },
            || {
                let picks =
                    BTreeMap::from([(1, pick(1, HASH)), (2, pick(2, SECOND)), (3, pick(3, HASH))]);
                app.submit_picks(&qb, &mut st, "s", &show, picks, &tasks)
                    .unwrap();
            },
        );
        let saved = app.read();
        assert_eq!(saved["jobs"].as_object().unwrap().len(), 2);
        assert_eq!(crate::recovery::quality_budget(&saved), 0);
        assert_eq!(saved["_quality"]["manual"]["movie-5"], "Requested upgrade");
        assert!(saved["_upgrades"]["movie-5"]["_parks"].is_null());
    });
}

#[test]
fn full_download_queue_defers_movies_upgrades_and_offline_anime() {
    mounted(|app, _| {
        with_env(&[("DOWNLOAD_CONCURRENCY", "1")], || {
            let qb = Qb::connect(1).unwrap();
            let tag = format!("upgrade-{}", "a".repeat(32));
            let tasks = [local_task(&tag, HASH, "downloading")];
            for reason in ["movie", "upgrade", "offline"] {
                let mut st = initial(&app);
                st["jobs"] = json!({});
                st["status"]["s"] = json!({});
                st["_upgrades"]["m"] = json!({"movieId":"m","tag":tag,"_expected":HASH});
                let mut row = json!({"n":1,"url":format!("magnet:?xt=urn:btih:{SECOND}")});
                match reason {
                    "movie" => st["shows"]["s"] = movie(),
                    "upgrade" => row["movieId"] = json!("another"),
                    _ => st["jobs"]["xl"] = json!({"key":"other","_xl":{},"at":now()}),
                }
                app.commit(&st).unwrap();
                let show = st["shows"]["s"].clone();
                let picks = BTreeMap::from([(1, row)]);
                with_http(
                    |_| panic!("no upgrade should be paused"),
                    || {
                        if reason == "offline" {
                            app.submit_picks(&Qb::disconnected(), &mut st, "s", &show, picks, &[])
                        } else {
                            app.submit_picks(&qb, &mut st, "s", &show, picks, &tasks)
                        }
                    },
                )
                .unwrap();
                let saved = app.read();
                assert!(saved["status"]["s"]["retryAt"].is_number(), "{reason}");
                assert!(saved["status"]["s"]["errors"].is_null(), "{reason}");
                assert_eq!(saved["_upgrades"]["m"]["_resuming"], Value::Null);
                assert_eq!(
                    saved["jobs"].as_object().unwrap().len(),
                    usize::from(reason == "offline")
                );
            }
        })
    });
}

#[test]
fn unconfirmed_yield_defers_anime_without_adding_or_forgetting_the_receipt() {
    mounted(|app, _| {
        with_env(&[("DOWNLOAD_CONCURRENCY", "1")], || {
            let mut st = initial(&app);
            st["jobs"] = json!({});
            let tag = format!("upgrade-{}", "a".repeat(32));
            st["_upgrades"]["m"] = json!({"movieId":"m","tag":tag,"_expected":HASH});
            app.commit(&st).unwrap();
            let tasks = vec![local_task(&tag, HASH, "stalledDL")];
            let fresh = tasks.clone();
            let show = st["shows"]["s"].clone();
            let qb = Qb::connect(1).unwrap();
            with_http(
                move |req| match req.url().path() {
                    "/api/v2/torrents/info" => reply(json!(fresh)),
                    "/api/v2/torrents/stop" => Err("timeout"),
                    other => panic!("{other}"),
                },
                || {
                    let picks = BTreeMap::from([(
                        1,
                        json!({"n":1,"url":format!("magnet:?xt=urn:btih:{SECOND}")}),
                    )]);
                    app.submit_picks(&qb, &mut st, "s", &show, picks, &tasks)
                        .unwrap();
                },
            );
            let saved = app.read();
            assert!(saved["jobs"].as_object().unwrap().is_empty());
            assert!(saved["status"]["s"]["retryAt"].is_number());
            assert!(saved["status"]["s"]["errors"].is_null());
            assert_eq!(saved["_upgrades"]["m"]["_resuming"], true);
            assert!(saved["_upgrades"]["m"]["_parkedUntil"].is_null());
        })
    });
}

#[test]
fn delayed_offers_require_the_same_status_and_show_and_capacity() {
    mounted(|service, _| {
        let mut st = initial(&service);
        st["jobs"] = json!({});
        st["status"]["s"] = json!({"at":now()});
        service.commit(&st).unwrap();
        let qb = Qb::connect(1).unwrap();
        let round = super::Round {
            qb,
            tasks: vec![],
            published: vec![],
        };
        let make = || super::Offer {
            show: st["shows"]["s"].clone(),
            key: "s".into(),
            status: st["status"]["s"].clone(),
            picks: BTreeMap::new(),
        };
        for which in ["show", "status", "empty"] {
            let mut offer = make();
            match which {
                "show" => offer.show["title"] = json!("Updated"),
                "status" => offer.status["at"] = json!(0),
                _ => {}
            }
            service.submit(&round, offer, None).unwrap();
            assert_eq!(service.read(), st);
        }
        let mut offer = make();
        offer.picks.insert(1, json!({"n":1}));
        with_env(&[("DOWNLOAD_CONCURRENCY", "1")], || {
            let busy = super::Round {
                qb: Qb::connect(1).unwrap(),
                tasks: vec![local_task("unrelated", HASH, "queuedDL")],
                published: vec![],
            };
            service.submit(&busy, offer, None).unwrap();
        });
        assert!(service.read()["status"]["s"]["retryAt"].is_number());
        let mut saved = service.read();
        saved["history"]["s"] = json!({"1":{"path":"old"},"unknown":{}});
        saved["_quality"]["cleanup"] = json!({"q":{"retry":0},"xl":{"retry":0}});
        saved["jobs"]["xl"] = json!({"state":"完成","_xl":{}});
        service.commit(&saved).unwrap();
        with_env(&[("QB_URL", "")], || {
            assert!(service.poll().unwrap().unwrap().published.is_empty())
        });
        assert!(service.read()["_quality"]["cleanup"]["q"]["attempts"].is_null());
    });
    let temp = tempfile::tempdir().unwrap();
    let preview = service(&temp, true, false);
    preview.discover_due(|_| panic!()).unwrap();
}

#[test]
fn mapped_anime_closes_only_after_the_last_real_gap_is_filled() {
    mounted(|app, base| {
        let mut st = app.read();
        st["live"] = json!(true);
        let mut v = anime();
        merge(
            &mut v,
            json!({"bgm":664389,"total":0,"skip":[4],"start":5,"feeds":[{"url":"https://feed.invalid/feed","offset":-27}]}),
        );
        st["shows"]["s"] = v;
        st["status"]["s"] = json!({"displayTotal":24,"have":(1..=24).collect::<Vec<_>>()});
        app.commit(&st).unwrap();
        for n in 1..=24 {
            if n != 4 {
                local_episode(base, n);
            }
        }
        with_http(
            |req| match req.url().path() {
                "/v0/subjects/664389" => reply(json!({"eps":12})),
                "/v0/episodes" => reply(
                    json!({"data":(40..=51).map(|n|json!({"sort":n,"airdate":"2020-01-01"})).collect::<Vec<_>>()}),
                ),
                "/feed" => raw("<rss><channel/></rss>"),
                _ => panic!("{}", req.url()),
            },
            || {
                app.discover_with_guide(
                    |_| {
                        Ok(Some(AnimeGuide {
                            archive_first: 0,
                            first: 13,
                            total: 24,
                            aired: true,
                        }))
                    },
                    |_| panic!(),
                )
                .unwrap();
                let mut st = app.read();
                assert_eq!(st["shows"]["s"]["total"], 24);
                assert_eq!(st["status"]["s"]["confirmedTotal"], 24);
                assert_eq!(st["shows"]["s"]["enabled"], true);
                st["status"]["s"]["at"] = json!(0);
                app.commit(&st).unwrap();
                local_episode(base, 4);
                app.discover_with_guide(|_| panic!("still fresh"), |_| panic!())
                    .unwrap();
                let saved = app.read();
                assert_eq!(saved["status"]["s"]["finished"], true);
                assert_eq!(saved["shows"]["s"]["enabled"], false);
                assert_eq!(saved["status"]["s"]["gaps"], json!([]));
                assert_eq!(saved["history"], st["history"]);
                assert_eq!(
                    app.snapshot(&json!({"compact":true}))["items"][0]["status"],
                    "已完成"
                );
            },
        );
    });
}

#[test]
fn missing_count_retries_excludes_specials_and_keeps_ongoing_shows_active() {
    mounted(|app, base| {
        for n in 1..=12 {
            local_episode(base, n);
        }
        for (total, aired, closed) in [(12, true, true), (25, false, false)] {
            let mut st = app.read();
            st["live"] = json!(true);
            let mut v = anime();
            merge(&mut v, json!({"bgm":1,"total":0,"automatic":true}));
            st["shows"]["s"] = v;
            st["status"]["s"] = json!({"displayTotal":12,"metadata":now()-3601});
            app.commit(&st).unwrap();
            with_http(
                move |req| match req.url().path() {
                    "/v0/subjects/1" => reply(json!({"eps":0,"total_episodes":13})),
                    "/v0/episodes" => Err("offline"),
                    "/subject/1/ep" => {
                        let mut data = (1..=12)
                            .map(|n| json!({"sort":n,"type":0,"airdate":"2020-01-01"}))
                            .collect::<Vec<_>>();
                        data.push(json!({"sort":6.5,"type":1,"airdate":"2020-01-01"}));
                        reply(json!({"id":1,"eps":data}))
                    }
                    "/api/seasons/anime" => {
                        reply(json!({"ok":true,"data":{"byWeekday":[{"animes":[
                            {"bgmId":9,"title":{"primary":"Other"},"episodes":1},
                            {"bgmId":1,"title":{"primary":"Show"},"episodes":total}
                        ]}]}}))
                    }
                    "/feed" => raw("<rss><channel/></rss>"),
                    _ => panic!("{}", req.url()),
                },
                || {
                    app.discover_with_guide(
                        |_| {
                            Ok(Some(AnimeGuide {
                                archive_first: 0,
                                first: 1,
                                total,
                                aired,
                            }))
                        },
                        |_| panic!(),
                    )
                    .unwrap();
                    let saved = app.read();
                    assert_eq!(saved["shows"]["s"]["total"], total);
                    assert_eq!(saved["shows"]["s"]["enabled"], !closed);
                    assert_eq!(saved["status"]["s"]["finished"] == true, closed);
                    assert_eq!(
                        saved["status"]["s"]["aired"],
                        json!((1..=12).collect::<Vec<_>>())
                    );
                },
            );
        }
    });
}

#[test]
fn deferred_xunlei_refusal_uses_qb_only_for_an_unclaimed_release() {
    mounted(|app, _| {
        let tag = "af-0123456789abcdef0123456789abcdef";
        let mut st = app.read();
        st["live"] = json!(true);
        st["shows"]["s"] = movie();
        st["jobs"][tag] = json!({"key":"s","kind":"movie","n":1,"tag":tag,"_expected":HASH,"url":format!("magnet:?xt=urn:btih:{HASH}"),"_selectFeature":{"kind":"movie"},"_xl":{"digest":HASH,"dest":"dir","indices":[1]}});
        with_env(&[("XUNLEI_API_KEY", "test")], || {
            with_http(
                move |r| match r.url().path() {
                    "/v1/tasks" => reply(json!({"operation":{"status":"failed"}})),
                    "/api/v2/torrents/add" => raw("Ok."),
                    path => panic!("{path}"),
                },
                || {
                    let qb = Qb::connect(1).unwrap();
                    advance(&app, &Qb::disconnected(), &mut st, tag, &[]).unwrap();
                    assert!(st["jobs"][tag]["_xl"].is_object());
                    st["shows"]["s"]["enabled"] = json!(false);
                    advance(&app, &qb, &mut st, tag, &[]).unwrap();
                    assert!(st["jobs"][tag]["_xl"].is_object());
                    st["shows"]["s"]["enabled"] = json!(true);
                    assert_eq!(
                        advance(
                            &app,
                            &qb,
                            &mut st,
                            tag,
                            &[local_task("other", HASH, "downloading")]
                        ),
                        Err(crate::downloads::DUPLICATE)
                    );
                    advance(&app, &qb, &mut st, tag, &[]).unwrap();
                    let job = &app.read()["jobs"][tag];
                    assert!(job["_xl"].is_null());
                    assert_eq!(job["_expected"], HASH);
                    assert_eq!(job["_selectFeature"]["kind"], "movie");
                },
            );
        });
    });
}

#[test]
fn transfer_poll_ignores_busy_and_superseded_receipts() {
    mounted(|app, _| {
        let mut st = app.read();
        st["live"] = json!(true);
        st["_upgrades"]["m"] = json!({"tag":"active","state":"下载中","_expected":HASH});
        app.commit(&st).unwrap();
        {
            let _busy = app.transfers.lock().unwrap();
            with_http(
                |_| reply(json!([])),
                || assert!(app.poll().unwrap().is_some()),
            );
        }
        assert_eq!(app.read()["_upgrades"], st["_upgrades"]);
        let writer = app.clone();
        with_http(
            move |_| {
                let mut current = writer.read();
                current["_upgrades"]["m"] =
                    json!({"tag":"replacement","state":"提交中","_expected":SECOND});
                writer.commit(&current)?;
                reply(json!([]))
            },
            || assert!(app.poll().unwrap().is_some()),
        );
        let latest = app.read();
        assert_eq!(latest["_upgrades"]["m"]["tag"], "replacement");
        assert_eq!(latest["_upgrades"]["m"]["state"], "提交中");
    });
}

#[test]
fn prefers_translatable_tracks_over_raw_at_equal_resolution() {
    let raw = json!({"title":"Show 1080p [RAW]","score":800,"seeders":30});
    let foreign = json!({"title":"Show 1080p [EN]","score":700,"seeders":20});
    let chinese = json!({"title":"Show 1080p","subtitle":"CHS","score":100,"seeders":3});
    assert!(super::priority(&chinese, true) > super::priority(&foreign, true));
    assert!(super::priority(&foreign, true) > super::priority(&raw, true));
    assert!(super::priority(&raw, false) > super::priority(&foreign, false));
}

#[test]
fn repeated_delivery_after_restart_does_not_repeat_the_notification() {
    with_env(&[("WEBHOOK", "http://localhost.invalid")], || {
        let mut st = json!({"shows":{"a":{"title":"海岸","notify":true}},"events":[],"outbox":[],"notes":{}});
        let mut legacy = st.clone();
        super::record_receipt(&mut legacy, "a", 6, json!({"device":1}));
        super::record_receipt(&mut legacy, "a", 8, json!({"identity":[7,8,9]}));
        assert_eq!(legacy["history"]["a"]["6"]["device"], 1);
        let receipt = json!({"path":"S02E07","url":"fixture","device":1,"identity":[7,8,9]});
        super::record_receipt(&mut st, "a", 7, receipt.clone());
        st["notes"] = json!({});
        st["events"][0]["at"] = json!(0);
        super::record_receipt(&mut st, "a", 7, receipt);
        assert_eq!(st["events"].as_array().unwrap().len(), 1);
        assert_eq!(st["outbox"].as_array().unwrap().len(), 1);
    });
}

#[test]
fn ani_rss_handoff_uses_the_same_gap_and_never_dispatches_with_a_pending_transfer() {
    let temp = tempfile::tempdir().unwrap();
    let app = service(&temp, true, false);
    let mut st = app.read();
    let mut show = anime();
    show["total"] = json!(12);
    st["inventory"]["Show/1"] = json!([
        "Show S01E01.mkv",
        "Show S01E02.mkv",
        "Show S01E03.mkv",
        "Show S01E04.mkv",
        "Show S01E05.mkv",
        "Show S01E06.mkv",
        "Show S01E08.mkv",
        "Show S00E07.mkv",
        "Show S02E07.mkv"
    ]);
    st["status"]["s"] = json!({"aired":[1,2,3,4,5,6,7,8]});
    let feed = rss(&[
        (7, "[A] Show 07 1080p", HASH),
        (7, "[B] Show 07 1080p", HASH),
        (8, "Show 08", SECOND),
    ]);
    let feed = feed.replace(
        "<item>",
        "<item><pubDate>Mon, 16 Jan 2023 12:00:00 +0000</pubDate>",
    );
    with_http(
        move |_| raw(feed.clone()),
        || {
            let r = review(&app, &st, "s", &show).unwrap();
            assert_eq!(r.info["decisions"][0]["at"], 1673870400);
            assert_eq!(r.info["gaps"], json!([7]));
            assert_eq!(r.picks.keys().copied().collect::<Vec<_>>(), [7]);
            for state in [
                "提交中",
                "等待下载器确认",
                "stoppedDL",
                "downloading",
                "核验文件",
            ] {
                st["jobs"]["owner"] =
                    json!({"key":"s","tag":"owner","n":7,"state":state,"_expected":HASH});
                assert!(review(&app, &st, "s", &show).unwrap().picks.is_empty());
            }
            st["jobs"] = json!({});
            st["inventory"]["Show/1"]
                .as_array_mut()
                .unwrap()
                .push(json!("Show S01E07.mkv"));
            assert!(review(&app, &st, "s", &show).unwrap().picks.is_empty());
        },
    );
}
