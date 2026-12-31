use super::{
    DUPLICATE, IN_FLIGHT, INVALID, Qb, Transfer, collides, completed, control, digest, guard_start,
    info_bytes, magnet, remote, report, selection, skip, status, submission_url, task,
    torrent_hash, xunlei_load,
};
use crate::{
    Acquisition, Result, merge, now,
    quality::failover::COOLING,
    s,
    support::{reply, with_env, with_http},
};
use axum::http::Response as Http;
use reqwest::blocking::Response;
use serde_json::{Value, json};
use std::{fs, path::Path, sync::Arc};

pub(crate) const HASH: &str = "abcdef0123456789abcdef0123456789abcdef01";
pub(crate) const SECOND: &str = "123456789abcdef0123456789abcdef012345678";
pub(crate) const TORRENT: &[u8] = b"d4:infod1:ai1eee";
pub(crate) fn raw(body: impl Into<Vec<u8>>) -> Result<Response> {
    Ok(Http::new(body.into()).into())
}
pub(crate) fn mounted(test: impl FnOnce(Arc<Acquisition>, &Path)) {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let roots = ["LIBRARY", "STAGE", "MOVIE_LIBRARY", "SERIES_LIBRARY"].map(|key| {
        let p = base.join(key);
        fs::create_dir(&p).unwrap();
        fs::write(p.join(".media-subscriptions-root"), "").unwrap();
        (key, p)
    });
    let mut env = roots
        .iter()
        .map(|(k, p)| (*k, p.to_str().unwrap()))
        .collect::<Vec<_>>();
    env.extend([
        ("QB_URL", "http://qb.invalid/"),
        ("QB_STAGE", "/stage/"),
        ("MIN_GIB", "0"),
    ]);
    with_env(&env, || {
        let (service, _rx) =
            Acquisition::open(base.join("state"), "test".into(), false, false).unwrap();
        test(service, &base)
    })
}
pub(crate) fn local_task(tag: &str, hash: &str, state: &str) -> Value {
    json!({"tags":tag,"hash":hash,"save_path":format!("/stage/{tag}/"),"state":state,"progress":0,"dlspeed":0})
}

#[test]
fn rejects_ambiguous_magnets_and_corrupt_bencoding() {
    assert_eq!(digest(&HASH.to_uppercase()).as_deref(), Some(HASH));
    for invalid in ["0".repeat(40), "g".repeat(40), String::new()] {
        assert_eq!(digest(&invalid), None);
    }
    let base32 = "7".repeat(32);
    assert_eq!(
        magnet(&format!("magnet:?xt=urn:btih:{base32}")),
        Some("f".repeat(40))
    );
    for rhs in [
        "a".repeat(8200),
        format!("{HASH}&xt=urn:btih:{HASH}"),
        "8".repeat(32),
    ] {
        assert_eq!(magnet(&format!("magnet:?xt=urn:btih:{rhs}")), None);
    }
    assert_eq!(info_bytes(TORRENT), Some(b"d1:ai1ee".as_slice()));
    assert_eq!(info_bytes(b"d1:al2:okiee4:infodee"), None);
    assert_eq!(
        info_bytes(b"d1:al2:oki3ee4:infodee"),
        Some(b"de".as_slice())
    );
    for malformed in [
        b"x".as_slice(),
        b"d",
        b"dee",
        b"diee",
        b"d4:infoi1ee",
        b"d4:infode4:infodee",
        b"d1:ade",
        b"d1x",
        b"d1xe",
        b"d1:adixeee",
        b"d1:adee",
    ] {
        assert_eq!(info_bytes(malformed), None);
    }
    assert_eq!(skip(&[b'l'; 50], 0, 0), None);
    for invalid in [
        b"12345678901:x".as_slice(),
        b"i\xffe",
        b"11:n",
        b"!",
        b"diee",
    ] {
        assert_eq!(skip(invalid, 0, 0), None);
    }
}

#[test]
fn binds_task_to_single_safe_tag_remote_path_and_consistent_hash() {
    assert_eq!(remote("one"), "/downloads/media-subscriptions/one");
    with_env(&[("QB_STAGE", "/stage/")], || {
        let mut row = local_task("job", HASH, "pausedUP");
        row["tags"] = json!(" , other, job");
        let mut job = json!({"tag":"job","hash":HASH});
        assert_eq!(task(&[], &job), Ok(None));
        assert_eq!(task(std::slice::from_ref(&row), &job), Ok(Some(&row)));
        assert_eq!(task(&[row.clone(), row.clone()], &job), Err(INVALID));
        job["_expected"] = json!(SECOND);
        assert_eq!(task(std::slice::from_ref(&row), &job), Err(INVALID));
        job["hash"] = json!(SECOND);
        job["_expected"] = json!(HASH);
        assert_eq!(task(std::slice::from_ref(&row), &job), Err(INVALID));
        row["save_path"] = json!("/other/job");
        assert_eq!(
            task(&[row], &json!({"tag":"job","hash":HASH})),
            Err(INVALID)
        );
        assert_eq!(
            task(
                &[local_task("../job", HASH, "pausedUP")],
                &json!({"tag":"../job","hash":HASH})
            ),
            Err(INVALID)
        );
        for state in [
            "uploading",
            "stalledUP",
            "pausedUP",
            "stoppedUP",
            "forcedUP",
            "queuedUP",
            "error",
        ] {
            assert_eq!(
                completed(&json!({"progress":1,"state":state})),
                state != "error"
            );
        }
        assert!(!completed(&json!({"progress":0.9,"state":"uploading"})));
    })
}

#[test]
fn accepts_qb_login_variants_and_rejects_missing_or_failed_sessions() {
    assert_eq!(Qb::connect(1).err(), Some("下载器未配置"));
    with_env(
        &[
            ("QB_URL", "http://qb.invalid"),
            ("QB_USER", "u"),
            ("QB_PASSWORD", "p"),
        ],
        || {
            for (status, cookie, body, expected) in [
                (
                    204,
                    "QBT_SID_host=test; Secure",
                    "",
                    Some("QBT_SID_host=test"),
                ),
                (204, "SID=x", "", Some("SID=x")),
                (204, "SID=", "", None),
                (200, "other=x", "Ok.\n", Some("")),
                (200, "other=x", "Fails.", None),
                (401, "SID=y", "Ok.", None),
            ] {
                with_http(
                    move |req| {
                        assert_eq!(req.url().path(), "/api/v2/auth/login");
                        assert_eq!(
                            req.body().unwrap().as_bytes().unwrap(),
                            b"username=u&password=p"
                        );
                        Ok(Http::builder()
                            .status(status)
                            .header("set-cookie", "malformed")
                            .header("set-cookie", "unknown=y")
                            .header("set-cookie", cookie)
                            .body(body)
                            .unwrap()
                            .into())
                    },
                    || match expected {
                        Some(c) => assert_eq!(Qb::connect(1).unwrap().cookie, c),
                        None => assert_eq!(Qb::connect(1).err(), Some("下载器登录失败")),
                    },
                )
            }
            with_http(
                |_| Err("offline"),
                || assert_eq!(Qb::connect(1).err(), Some("下载器登录失败")),
            );
        },
    )
}

#[test]
fn caches_downloader_status_and_checks_responses() {
    mounted(|service, _| {
        with_env(&[("QB_URL", "")], || assert!(status(&service).is_null()));
        with_http(
            |req| match req.url().path() {
                "/api/v2/app/version" => raw(" v5.2.1 "),
                "/api/v2/torrents/info" => reply(
                    json!([{"state":"downloading"},{"state":"forcedDL"},{"state":"queuedDL"}]),
                ),
                path => panic!("{path}"),
            },
            || {
                assert!(status(&service).is_null());
                service.refresh_downloader();
                assert_eq!(
                    status(&service),
                    json!({"version":"v5.2.1","connected":true,"total":3,"downloading":2})
                )
            },
        );
        with_http(
            |_| raw("invalid"),
            || {
                service.refresh_downloader();
                assert_eq!(status(&service)["connected"], true);
                service.downloader.lock().unwrap().0 = now() - 11;
                service.refresh_downloader();
                assert_eq!(status(&service), json!({"connected":false}));
                assert_eq!(report(), Err(INVALID));
            },
        );
        let qb = Qb::connect(1).unwrap();
        with_http(
            |_| reply(json!([42])),
            || assert_eq!(qb.tasks(), Err(INVALID)),
        );
        for state in ["connected", "firewalled", "disconnected"] {
            with_http(
                move |_| reply(json!({"connection_status":state})),
                || assert_eq!(qb.online(), state != "disconnected"),
            )
        }
    })
}

fn archived_anime_task() -> Value {
    json!({
        "category":"ani-rss","save_path":"/media/番剧/示例/Season 1","state":"missingFiles",
        "added_on":100,"completion_on":200,"downloaded":11000,"size":10000,
        "progress":0,"completed":0,"dlspeed":0,"upspeed":0
    })
}

fn check_anime_start(st: &Value, task: &Value) -> Result<()> {
    let response = json!([task]);
    with_http(
        move |r| {
            assert_eq!(r.method(), "GET");
            assert_eq!(r.url().path(), "/api/v2/torrents/info");
            reply(response.clone())
        },
        || guard_start(st),
    )
}

#[test]
fn protects_external_anime_tasks_unless_archival_evidence_is_complete() {
    mounted(|service, _| {
        let st = service.read();
        let archived = archived_anime_task();
        for progress in [json!(0), json!(0.0)] {
            let mut task = archived.clone();
            task["progress"] = progress;
            assert_eq!(check_anime_start(&st, &task), Ok(()));
        }
        assert_eq!(archived, archived_anime_task());
        let blocked = Err("番剧目录仍有外部未完成任务");
        for (key, bad) in [
            ("state", json!("downloading")),
            ("state", json!("stalledDL")),
            ("state", json!("pausedDL")),
            ("state", json!("stoppedDL")),
            ("state", json!("checkingDL")),
            ("state", json!("queuedDL")),
            ("category", json!("unrelated")),
            ("added_on", json!(0)),
            ("completion_on", json!(99)),
            ("completion_on", json!(1_000_000_000_000_000_i64)),
            ("downloaded", json!(9999)),
            ("size", json!(0)),
            ("dlspeed", json!(1)),
            ("upspeed", json!(1)),
            ("completed", json!(1)),
            ("progress", json!(0.3)),
            ("progress", json!(true)),
            ("progress", json!(-1)),
            // JSON has no NaN. Also check a non-finite literal on the wire below.
            ("progress", json!(f64::NAN)),
        ] {
            let mut row = archived.clone();
            row[key] = bad;
            assert_eq!(check_anime_start(&st, &row), blocked, "{key} in {row}");
        }
        for key in archived
            .as_object()
            .unwrap()
            .keys()
            .filter(|k| *k != "save_path")
        {
            let mut row = archived.clone();
            row.as_object_mut().unwrap().remove(key);
            assert_eq!(check_anime_start(&st, &row), blocked, "missing {key}");
        }
        let invalid = json!([archived])
            .to_string()
            .replace(r#""progress":0"#, r#""progress":NaN"#);
        with_http(
            move |_| raw(invalid.clone()),
            || assert!(guard_start(&st).is_err()),
        );
    });
}

#[test]
fn respects_exact_owned_tags_and_anime_directory_boundaries() {
    mounted(|_, _| {
        let mut row = archived_anime_task();
        row["state"] = json!("downloading");
        row["tags"] = json!("other, owned");
        let blocked = Err("番剧目录仍有外部未完成任务");
        assert_eq!(
            check_anime_start(&json!({"jobs":{"own":{}}}), &row),
            blocked
        );
        assert_eq!(
            check_anime_start(&json!({"jobs":{"owned":{}}}), &row),
            Ok(())
        );
        row["progress"] = json!(1.0);
        assert_eq!(check_anime_start(&json!({}), &row), Ok(()));
        row["progress"] = json!(0);
        row["save_path"] = json!("/media/番剧2");
        assert_eq!(check_anime_start(&json!({}), &row), Ok(()));
        row["save_path"] = json!("/media/番剧");
        assert_eq!(check_anime_start(&json!({}), &row), blocked);
    });
}

#[test]
fn task_retry_after_pause_reuses_the_owned_download() {
    mounted(|app, _| {
        let mut st = app.read();
        st["shows"]["s"] = json!({"enabled":true,"skip":[]});
        st["jobs"]["j"] = json!({"key":"s","n":1,"hash":HASH,"tag":"j","_retryAt":1});
        app.commit(&st).unwrap();
        app.command("pause", &json!({})).unwrap();
        assert!(app.read()["jobs"]["j"].get("_retryAt").is_none());
        with_http(
            |req| {
                assert_eq!(req.url().path(), "/api/v2/torrents/info");
                reply(json!([local_task("j", HASH, "stalledDL")]))
            },
            || {
                app.command("retry", &json!({"tag":"j"})).unwrap();
                let saved = app.read();
                assert_eq!(saved["jobs"]["j"]["hash"], HASH);
                assert_eq!(saved["jobs"].as_object().unwrap().len(), 1);
            },
        );
    });
}

#[test]
fn controls_only_owned_active_tasks_preserving_external_files() {
    mounted(|_, _| {
        let mut st = json!({"events":[],"shows":{"s":{"skip":[]}},"jobs":{"j":{"key":"s","tag":"j","n":2,"hash":HASH,"_watch":{},"_starting":true,"_swap":{"next":{"tag":"other"}}}}});
        assert!(control(&mut st, "retry", "missing").is_err());
        for field in ["_selecting", "_selectionFailed"] {
            st["jobs"]["j"][field] = json!(true);
            assert_eq!(
                control(&mut st, "startTask", "j"),
                Err("请先重新核对下载文件")
            );
            st["jobs"]["j"][field] = json!(false);
        }
        let task = local_task("j", HASH, "stalledDL");
        with_http(
            move |req| {
                if req.url().path().ends_with("/info") {
                    return reply(json!([task]));
                }
                assert!(matches!(
                    req.url().path(),
                    "/api/v2/torrents/start" | "/api/v2/torrents/stop" | "/api/v2/torrents/delete"
                ));
                assert_eq!(
                    req.body().unwrap().as_bytes().unwrap(),
                    format!("hashes={HASH}&deleteFiles=false").as_bytes()
                );
                raw("")
            },
            || {
                control(&mut st, "stop", "j").unwrap();
                assert_eq!(st["jobs"]["j"]["_manual"], true);
                assert!(st["jobs"]["j"]["_swap"].is_null());
                control(&mut st, "startTask", "j").unwrap();
                assert!(st["jobs"]["j"]["_manual"].is_null());
                control(&mut st, "retry", "j").unwrap();
                assert_eq!(st["jobs"]["j"]["state"], "等待下载器");
                control(&mut st, "deleteTask", "j").unwrap();
                assert_eq!(st["shows"]["s"]["skip"], json!([2]));
                assert!(control(&mut st, "stop", "j").is_err());
            },
        );
        with_http(
            |_| reply(json!([])),
            || {
                for skip in [json!([2]), Value::Null] {
                    st["shows"]["s"]["skip"] = skip.clone();
                    st["jobs"]["j"]["state"] = json!("异常");
                    assert!(control(&mut st, "retry", "j").is_err());
                    control(&mut st, "deleteTask", "j").unwrap();
                    assert_eq!(st["shows"]["s"]["skip"], skip);
                }
            },
        )
    })
}

#[test]
fn submits_only_new_torrents_and_persists_uncertain_add_results() {
    mounted(|service, _| {
        let qb = Qb::connect(1).unwrap();
        let mut st = service.read();
        let url = format!("magnet:?xt=urn:btih:{HASH}");
        let job = json!({"url":url});
        let duplicate = "下载器已有此版本或种子无效，请选择其他版本";
        assert_eq!(
            qb.submit(&service, &mut st, "s", job.clone(), &[json!({"hash":HASH})]),
            Err(duplicate)
        );
        for other in [json!({"url":url}), json!({"_expected":HASH})] {
            st["_upgrades"]["m"] = other;
            assert_eq!(
                qb.submit(&service, &mut st, "s", job.clone(), &[]),
                Err(duplicate)
            );
        }
        st["_upgrades"]["m"]["state"] = json!("完成");
        st["shows"]["s"]["kind"] = json!("anime");
        with_http(
            |req| {
                let body = std::str::from_utf8(req.body().unwrap().as_bytes().unwrap()).unwrap();
                assert!(body.contains("paused=false"));
                raw("Fails.")
            },
            || {
                assert_eq!(
                    qb.submit(&service, &mut st, "s", job, &[]),
                    Err("下载器拒绝任务")
                )
            },
        );
        let saved = service.read();
        let failed = saved["jobs"].as_object().unwrap().values().next().unwrap();
        assert_eq!(failed["state"], "异常");
        assert!(failed["error"].is_string());
        let upgrade = json!({"movieId":"m","url":format!("magnet:?xt=urn:btih:{SECOND}"),"_disc":true,"_file":{"size":1}});
        with_http(
            |req| {
                let body = std::str::from_utf8(req.body().unwrap().as_bytes().unwrap()).unwrap();
                assert!(body.contains("paused=true"));
                raw("Ok.")
            },
            || {
                qb.submit_with(
                    &mut |state| service.commit(state),
                    &mut st,
                    "m",
                    upgrade,
                    &[],
                )
                .unwrap()
            },
        );
        assert_eq!(st["_upgrades"]["m"]["_selecting"], true);
        assert!(s(&st["_upgrades"]["m"]["tag"]).starts_with("upgrade-"));
        let mut movie = json!({"url":"https://files.invalid/test"});
        st["shows"]["s"]["kind"] = json!("movie");
        with_http(
            |req| {
                if req.url().host_str() == Some("files.invalid") {
                    raw(TORRENT)
                } else {
                    assert!(
                        req.headers()["content-type"]
                            .to_str()
                            .unwrap()
                            .starts_with("multipart/form-data")
                    );
                    raw("Ok.")
                }
            },
            || {
                qb.submit(&service, &mut st, "s", movie.clone(), &[])
                    .unwrap()
            },
        );
        assert!(
            st["jobs"]
                .as_object()
                .unwrap()
                .values()
                .any(|j| j["kind"] == "movie"
                    && j["_expected"] == torrent_hash(TORRENT).unwrap()
                    && j["state"] == "等待下载器确认")
        );
        movie["_file"] = json!({});
        assert_eq!(
            qb.submit(&service, &mut st, "s", movie, &[]),
            Err("无法核实公开档案")
        );
    })
}

#[test]
fn validates_public_trackers_before_adding_to_magnets() {
    let raw = format!("magnet:?xt=urn:btih:{HASH}");
    let mut j = json!({"url":raw,"kind":"anime"});
    assert_eq!(submission_url(&j, "bad"), Ok(raw.clone()));
    j["kind"] = json!("series");
    assert_eq!(submission_url(&j, " "), Ok(raw.clone()));
    let first = "udp://tracker.example:80/announce";
    let second = "https://other.example/announce";
    let url = submission_url(&j, &format!("{first} {second} {first}")).unwrap();
    assert_eq!(url.matches("&tr=").count(), 2);
    assert_eq!(magnet(&url).as_deref(), Some(HASH));
    let many = (0..9)
        .map(|i| format!("https://host{i}.example/announce"))
        .collect::<Vec<_>>()
        .join(" ");
    for bad in [
        "bad",
        "udp://tracker.example/announce",
        "https://host.local/announce",
        "https://127.0.0.1/announce",
        "mailto:bad",
        &many,
        &"x".repeat(2049),
    ] {
        assert!(submission_url(&j, bad).is_err(), "{bad}");
    }
    for url in ["https://invalid.example", "not a link"] {
        merge(&mut j, json!({"url":url,"kind":"movie"}));
        assert!(submission_url(&j, first).is_err());
    }
}

#[test]
fn fails_closed_on_bad_client_configuration_or_action_error() {
    mounted(|_, _| {
        let builder = crate::network::builder(1).user_agent("bad\nvalue");
        assert_eq!(Qb::connect_with(builder).err(), Some("下载器连接失败"));
        let qb = Qb::connect(1).unwrap();
        with_http(
            |req| {
                let body = std::str::from_utf8(req.body().unwrap().as_bytes().unwrap()).unwrap();
                assert!(body.contains("paused=true"));
                raw("Ok.")
            },
            || {
                qb.add(
                    &json!({"url":format!("magnet:?xt=urn:btih:{HASH}"),"tag":"new"}),
                    None,
                    true,
                )
                .unwrap()
            },
        );
        let mut st = json!({"jobs":{"j":{"tag":"j","hash":HASH}}});
        with_http(
            |req| {
                if req.url().path().ends_with("/info") {
                    reply(json!([local_task("j", HASH, "stalledDL")]))
                } else {
                    Err("disconnected")
                }
            },
            || {
                assert_eq!(control(&mut st, "stop", "j"), Err("disconnected"));
                assert!(st["jobs"]["j"]["_manual"].is_null());
            },
        );
    })
}

#[test]
fn resolves_only_the_requested_episode_and_related_subtitles() {
    for mut job in [json!({"_file":{}}), json!({"_pack":{}})] {
        selection::bind(&mut job, &json!({"kind":"movie"}));
        assert!(job["_selectFeature"].is_null());
    }
    let mut j = json!({"url":"public","n":1});
    selection::bind(&mut j, &json!({"kind":"anime","season":1}));
    let resolve = |nodes: Value| {
        selection::xunlei(
            &j,
            &json!({"complete":true,"url":"public","resources":nodes}),
        )
    };
    assert!(selection::xunlei(&j, &json!({"complete":false})).is_err());
    assert!(selection::xunlei(&j, &json!({"complete":true,"url":"other"})).is_err());
    let file = |id: u64, name: &str| json!({"name":name,"file_index":id,"size_bytes":100});
    let main = file(12, "Ocean.S01E01.mkv");
    let second = file(2, "Ocean.S01E02.mkv");
    let files = json!([{"name":"Collection","resources":[main,second,file(5,"Ocean.S01E01.zh.ass"),file(4,"Ocean.S01E02.ass"),file(3,"Ocean.S01E01.sample.mp4"),file(7,"cover.jpg"),file(8,"PV01.mp4"),{"name":"Sample","resources":[file(0,"Ocean.mkv")]}]}]);
    assert_eq!(resolve(files), Ok(json!([5, 12])));
    assert_eq!(
        resolve(json!([
            file(1, "Movie.mkv"),
            file(0, "chs.srt"),
            file(2, "unrelated.ass")
        ])),
        Ok(json!([0, 1]))
    );
    assert_eq!(
        resolve(json!([main, file(0, "Ocean.S01E01.ass")])),
        Ok(json!([0, 12]))
    );
    for invalid in [
        json!([file(0, "Ocean.S02E01.mkv")]),
        json!([second]),
        json!([main, file(7, "Ocean.S01E01.4K.mkv")]),
        json!([main, file(12, "cover.jpg")]),
        json!([main, file(2, "ocean.s01e01.mkv")]),
        json!([file(1, "")]),
        json!([file(1, "a/b.mkv")]),
        json!([file(1, "..")]),
        json!([file(1, "a:b.mkv")]),
        json!([file(1, "a\nb.mkv")]),
        json!([{"name":"wrong.mkv","size_bytes":0,"file_index":0}]),
    ] {
        assert_eq!(resolve(invalid), Err(selection::INVALID));
    }
    mounted(|_, _| {
        for case in ["waiting", "ready", "magnet", "torrent", "stop"] {
            let mut st = json!({"jobs":{"j":{"tag":"j","hash":HASH,"state":"等待下载器","_manual":true,"_selectFeature":{"kind":"movie"}}}});
            if case == "magnet" {
                st["jobs"]["j"]["url"] = json!(format!("magnet:?xt=urn:btih:{HASH}"));
            }
            let mut t = local_task("j", HASH, "stoppedDL");
            t["size"] = json!(if case == "waiting" { 10 } else { 0 });
            assert!(!selection::ready(&st["jobs"]["j"], &t));
            let result = with_http(
                move |req| match req.url().path() {
                    "/api/v2/torrents/info" => reply(json!([t])),
                    "/api/v2/torrents/files" if case == "ready" => {
                        reply(json!([{"name":"Ocean.mkv","size":12,"index":0,"priority":1}]))
                    }
                    "/api/v2/torrents/files" => reply(json!([])),
                    "/api/v2/torrents/start" if matches!(case, "ready" | "magnet") => raw(""),
                    "/api/v2/torrents/stop" if case == "stop" => raw(""),
                    p => panic!("{p}"),
                },
                || {
                    control(
                        &mut st,
                        if case == "stop" { "stop" } else { "startTask" },
                        "j",
                    )
                },
            );
            assert_eq!(result.is_ok(), matches!(case, "ready" | "magnet" | "stop"));
            assert_eq!(
                st["jobs"]["j"]["_manual"].is_null(),
                matches!(case, "ready" | "magnet")
            );
            assert_eq!(st["jobs"]["j"]["_wanted"].is_array(), case == "ready");
        }
    });
}

#[test]
fn disables_unwanted_files_and_rechecks_priorities_before_starting() {
    mounted(|_, _| {
        let qb = Qb::connect(1).unwrap();
        for case in [
            "ok",
            "empty",
            "disabled",
            "duplicate",
            "bad",
            "changed",
            "vanished",
            "unchanged",
            "running",
            "partial",
        ] {
            let mut j = json!({"tag":"j","_expected":HASH,"_selectFeature":{"kind":"movie"}});
            let mut t = local_task(
                "j",
                HASH,
                if case == "running" {
                    "downloading"
                } else {
                    "pausedDL"
                },
            );
            if case == "partial" {
                t["progress"] = json!(0.3);
            }
            let mut changed = false;
            let result = with_http(
                move |req| match req.url().path() {
                    "/api/v2/torrents/info" => reply(json!([t])),
                    "/api/v2/torrents/files"
                        if case == "empty" || case == "vanished" && changed =>
                    {
                        reply(json!([]))
                    }
                    "/api/v2/torrents/files" => {
                        assert_eq!(req.url().query(), Some(format!("hash={HASH}").as_str()));
                        reply(json!([
                          {"index":9,"name":"Extra/PV.mp4","size":1,"priority":if changed && case!="unchanged"{0}else{1}},
                          {"index":if case=="duplicate"{9}else{5},"name":"film.mkv","size":if changed && case=="changed"{123}else{100},"priority":match case{"bad"=>5,"disabled"=>0,_=>7}},
                          {"index":2,"name":"film.预告片.mkv","size":2,"priority":if changed{0}else{6}}
                        ]))
                    }
                    "/api/v2/torrents/filePrio" => {
                        let form =
                            std::str::from_utf8(req.body().unwrap().as_bytes().unwrap()).unwrap();
                        assert_eq!(
                            form,
                            format!(
                                "hash={HASH}&id={}&priority=0",
                                if changed { "9" } else { "2%7C9" }
                            )
                        );
                        changed = true;
                        raw("")
                    }
                    path => panic!("{path}"),
                },
                || selection::prepare(&qb, &mut j),
            );
            match case {
                "ok" => {
                    assert_eq!(result, Ok(true));
                    assert_eq!(j["_wanted"], json!([["film.mkv", 100]]));
                    assert!(j["_selectFeature"].is_null());
                }
                "empty" => assert_eq!(result, Ok(false)),
                _ => assert_eq!(result, Err(selection::INVALID)),
            }
        }
    });
}

#[test]
fn offline_and_rejected_requests_are_distinct_from_unknown_submissions() {
    let mut job = json!({});
    super::observe_error(
        &mut job,
        &json!({"state":"error","error_string":"No space left on device"}),
    );
    assert_eq!(
        job["transferDetail"],
        "qBittorrent · No space left on device"
    );
    for private in [
        "/stage/private/path",
        "magnet:?xt=urn:btih:private",
        "token=private",
        "https://private/",
    ] {
        super::observe_error(&mut job, &json!({"state":"error","error_message":private}));
        assert!(!job.to_string().contains("private"));
    }
    super::observe_error(&mut job, &json!({"state":"missingFiles"}));
    assert_eq!(
        job["transferDetail"],
        "qBittorrent · 下载文件缺失（missingFiles）"
    );
    mounted(|service, _| {
        let mut st = service.read();
        st["shows"]["s"] = json!({"kind":"movie","enabled":true});
        let (offline, _) = with_env(&[("QB_URL", "")], Qb::poll);
        assert!(offline.add(&json!({}), None, false).is_err());
        let job = json!({"n":1,"url":format!("magnet:?xt=urn:btih:{HASH}")});
        let qb = Qb::connect(1).unwrap();
        with_http(
            |_| raw("Fails."),
            || {
                assert_eq!(
                    qb.submit(&service, &mut st, "s", job.clone(), &[]),
                    Err("下载器拒绝任务")
                );
            },
        );
        assert_eq!(
            qb.submit(&service, &mut st, "s", job.clone(), &[]),
            Err(super::DUPLICATE)
        );
        let upgrade = json!({"movieId":"m","url":format!("magnet:?xt=urn:btih:{SECOND}")});
        with_http(
            |_| raw("Fails."),
            || {
                assert_eq!(
                    qb.submit_with(
                        &mut |state| service.commit(state),
                        &mut st,
                        "m",
                        upgrade,
                        &[]
                    ),
                    Err("下载器拒绝任务")
                );
                assert_eq!(st["_upgrades"]["m"]["state"], "异常");
            },
        );
        st["jobs"]["other"] = json!({"key":"s","n":1,"_tried":[SECOND]});
        assert!(super::rejected(&st, "s", 1, "", Some(SECOND)));
        assert!(!super::rejected(&st, "unrelated", 1, "", Some(SECOND)));
        with_env(&[("QB_URL", ""), ("XUNLEI_PRIMARY", "1")], || {
            assert!(guard_start(&st).is_ok());
            st["shows"]["anime"] = json!({"kind":"anime","enabled":true});
            assert!(guard_start(&st).is_err());
        });
        let tag = format!("af-{}", "0".repeat(32));
        let mut xl = job;
        merge(
            &mut xl,
            json!({"kind":"movie","_expected":HASH,"tag":tag,"_xl":{"digest":HASH,"dest":"d"}}),
        );
        with_env(&[("XUNLEI_API_KEY", "test")], || {
            for engine in [&offline, &qb] {
                st["jobs"][&tag] = xl.clone();
                with_env(&[("STAGE", "/missing")], || {
                    with_http(
                        |_| reply(json!({"operation":{"status":"failed"}})),
                        || {
                            let transfer = super::Transfer {
                                save: &mut |state| service.commit(state),
                                qb: engine,
                                state: &mut st,
                                section: "jobs",
                                index: &tag,
                                payload: None,
                            };
                            assert!(transfer.try_xunlei().is_err());
                            assert!(st["jobs"][&tag].is_null());
                        },
                    )
                });
            }
            st["jobs"][&tag] = xl;
            let transfer = super::Transfer {
                save: &mut |state| service.commit(state),
                qb: &qb,
                state: &mut st,
                section: "jobs",
                index: &tag,
                payload: None,
            };
            assert_eq!(transfer.qbittorrent(), Err("迅雷任务尚未确认"));
        });
    });
}

#[test]
fn rejected_upgrades_recheck_free_space_before_qb_fallback() {
    mounted(|app, _| {
        let qb = Qb::connect(1).unwrap();
        with_env(
            &[("XUNLEI_API_KEY", "test"), ("TEST_QUALITY_DISK", "1")],
            || {
                with_http(
                    |req| {
                        assert_eq!(req.url().path(), "/v1/tasks");
                        reply(json!({"operation":{"status":"failed"}}))
                    },
                    || {
                        for size in [0, 1024, 60u64 << 30] {
                            let mut state = app.read();
                            state["_upgrades"]["k"] = json!({
                                "movieId":"k","kind":"movie","tag":format!("upgrade-{}", "a".repeat(32)),
                                "_expected":HASH,"url":format!("magnet:?xt=urn:btih:{HASH}"),
                                "_selectFeature":{"kind":"movie"},"version":{"size":size},
                                "_xl":{"dest":"d","digest":HASH,"indices":[0]}
                            });
                            let transfer = Transfer {
                                save: &mut |state| app.commit(state),
                                state: &mut state,
                                qb: &qb,
                                section: "_upgrades",
                                index: "k",
                                payload: None,
                            };
                            if size > 1024 {
                                assert!(matches!(
                                    transfer.try_xunlei(),
                                    Err("迅雷拒绝任务，等待可用下载器")
                                ));
                                assert!(state["_upgrades"]["k"].is_null());
                            } else {
                                assert!(transfer.try_xunlei().unwrap().is_some());
                                assert!(state["_upgrades"]["k"]["_xl"].is_null());
                                assert_eq!(state["_upgrades"]["k"]["_expected"], HASH);
                            }
                        }
                    },
                );
            },
        );
        with_http(
            |req| match req.url().path() {
                "/api/torrent/rel_private.torrent" => raw(b"d4:infod7:privatei1eee".to_vec()),
                "/api/v2/torrents/add" => raw("Ok."),
                path => panic!("{path}"),
            },
            || {
                let url = "https://anibt.net/api/torrent/rel_private.torrent";
                let mut state = app.read();
                let job = json!({"kind":"anime","movieId":"k","url":url});
                assert_eq!(
                    qb.submit(&app, &mut state, "k", job.clone(), &[]),
                    Err("画质任务需要独立提交")
                );
                qb.submit_with(&mut |state| app.commit(state), &mut state, "k", job, &[])
                    .unwrap();
                assert_eq!(state["_upgrades"]["k"]["url"], url);
                assert!(state["_upgrades"]["k"]["_xl"].is_null());
            },
        );
    });
}

#[test]
fn new_upgrades_use_qb_when_xunlei_is_full_without_moving_live_receipts() {
    mounted(|app, root| {
        let xl = root.join("xl");
        fs::create_dir(&xl).unwrap();
        fs::write(xl.join(".media-subscriptions-root"), "").unwrap();
        let mut state = app.read();
        for i in 0..4 {
            state["_upgrades"][i.to_string()] = json!({"state":"下载中","_xl":{"id":i}});
        }
        state["jobs"]["old"] = json!({"state":"完成","_xl":{"id":"old"}});
        state["_upgrades"]["verify"] = json!({"state":"待核验","_xl":{"id":"done"}});
        state["_upgrades"]["qb"] = json!({"state":"下载中"});
        assert_eq!(xunlei_load(&state), 4);
        state["jobs"]["pending"] = json!({"state":"等待迅雷确认","_xl":{"digest":SECOND}});
        assert_eq!(xunlei_load(&state), 5);
        let before = state.clone();
        let qb = Qb::connect(1).unwrap();
        let job = json!({"movieId":"new","kind":"movie","url":format!("magnet:?xt=urn:btih:{HASH}"),
            "_selectFeature":{"kind":"movie"},"version":{"size":1048576}});
        with_env(
            &[
                ("TEST_QUALITY_DISK", "1"),
                ("XUNLEI_PRIMARY", "1"),
                ("XUNLEI_STAGE", xl.to_str().unwrap()),
                ("XUNLEI_API_KEY", "test"),
            ],
            || {
                with_http(
                    |req| {
                        assert_eq!(req.url().path(), "/api/v2/torrents/add");
                        raw("Ok.")
                    },
                    || {
                        qb.submit_with(&mut |st| app.commit(st), &mut state, "new", job, &[])
                            .unwrap();
                    },
                )
            },
        );
        let new = state["_upgrades"]
            .as_object_mut()
            .unwrap()
            .remove("new")
            .unwrap();
        assert!(new["_xl"].is_null());
        assert!(new["previousTransfer"].is_null());
        assert_eq!(new["_expected"], HASH);
        assert_eq!(before, state);
        state["jobs"]["pending"]["state"] = json!("取消");
        assert_eq!(xunlei_load(&state), 4);
    });
}

#[test]
fn transfer_collisions_include_pending_swaps_and_only_active_jobs() {
    let url = format!("magnet:?xt=urn:btih:{HASH}");
    let job = json!({"_expected":HASH,"url":url});
    for (other, collision) in [
        (json!({"state":"取消","_expected":HASH}), false),
        (
            json!({"_expected":SECOND,"_swap":{"next":{"_expected":HASH}}}),
            true,
        ),
        (json!({"_expected":SECOND,"url":url}), true),
        (json!({"_expected":SECOND,"url":"other"}), false),
    ] {
        assert_eq!(collides(&json!({"other":other}), &job), collision);
    }
    assert!(!collides(
        &json!({"other":{"_expected":SECOND}}),
        &json!({"_expected":HASH})
    ));
    let st = json!({"jobs":{"parked":{"_xl":{},"_parkedUntil":now()+60}},
                    "_upgrades":{"active":{"_xl":{}},"finished":{"_xl":{},"state":"完成"}}});
    assert_eq!(xunlei_load(&st), 1);
}

#[test]
fn transfer_submission_checks_standby_and_cooldown_before_persisting() {
    mounted(|service, _| {
        let qb = Qb::connect(1).unwrap();
        let mut st = service.read();
        let url = format!("magnet:?xt=urn:btih:{HASH}");
        let upgrade = json!({"movieId":"m","url":url});
        st["_quality"]["standby"]["m"] = json!({"_expected":HASH});
        for (key, job, reason) in [
            ("other", json!({"movieId":"other","url":url}), IN_FLIGHT),
            ("m", upgrade.clone(), DUPLICATE),
            ("show", json!({"url":url,"n":1}), DUPLICATE),
        ] {
            assert_eq!(
                qb.submit_with(&mut |_| panic!("must not reserve"), &mut st, key, job, &[]),
                Err(reason)
            );
        }
        st["_quality"]["standby"] = json!({});
        st["_quality"]["rejected"]["other"]["attempts"][HASH] =
            json!({"at":now(),"reason":"下载停滞"});
        assert_eq!(
            qb.submit_with(
                &mut |_| panic!("must not reserve"),
                &mut st,
                "m",
                upgrade,
                &[]
            ),
            Err(COOLING)
        );
    });
}

#[test]
fn transfer_submission_rolls_back_reservation_when_checkpoint_fails() {
    mounted(|service, _| {
        let qb = Qb::connect(1).unwrap();
        let mut st = service.read();
        let job = json!({"movieId":"m","url":format!("magnet:?xt=urn:btih:{HASH}")});
        let result = qb.submit_with(
            &mut |state| {
                let receipt = &state["_upgrades"]["m"];
                assert_eq!(receipt["_expected"], HASH);
                assert_eq!(receipt["state"], "提交中");
                Err("无法保存任务")
            },
            &mut st,
            "m",
            job,
            &[],
        );
        assert_eq!(result, Err("无法保存任务"));
        assert!(st["_upgrades"].get("m").is_none());
    });
}
