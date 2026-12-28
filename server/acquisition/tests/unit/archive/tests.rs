use super::{
    INVALID, available, disc_path, disc_title, episode, item, link, metadata, prepare, public,
    root, safe, same, search, space, table, torrent, verify, verify_contents,
};
use crate::{
    delivery,
    downloads::{self, Qb},
    support::{reply, with_env, with_http},
};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::{fs, path::Path};
#[test]
fn reject_ambiguous_file_lists() {
    let a = json!({"name":"demo/a.mp4","index":0,"priority":1,"size":234,"progress":0});
    let mut b = a.clone();
    b["index"] = json!(1);
    b["name"] = json!("demo/A.mp4");
    assert!(table("demo", &[a.clone(), b.clone()]).is_err());
    b["name"] = json!("demo/../x.mp4");
    assert!(table("demo", &[b]).is_err());
    assert!(table("demo", &[a]).is_ok());
}
#[test]
fn archive_requires_one_original_with_the_same_identity() {
    let show = json!({"kind":"movie","title":"Ocean","year":1930,"ref":"tmdb:12"});
    let doc = json!({"identifier":"abc","title":"Ocean","year":1930});
    let mut record = json!({"metadata":{"identifier":"abc","title":"Ocean","date":"1930-01-01"},"files":[{"name":"abc_archive.torrent","format":"Archive BitTorrent"},{"name":"Ocean.mp4","source":"original","height":720,"length":"1600","size":"2000000","sha1":"a".repeat(40)}]});
    assert_eq!(
        item(&show, &doc, &record).unwrap()["_file"]["path"],
        "abc/Ocean.mp4"
    );
    record["metadata"]["tmdbid"] = json!("13");
    assert!(item(&show, &doc, &record).is_none());
}

pub(crate) fn show() -> Value {
    json!({"kind":"movie","title":"Ocean","year":1930,"ref":"tmdb:12"})
}
pub(crate) fn doc() -> Value {
    json!({"identifier":"abc","title":"Ocean","year":"1930"})
}
fn sha(data: &[u8]) -> String {
    downloads::hex(&Sha1::digest(data))
}
const RAW: &[u8] = b"d4:infod4:name3:abcee";
pub(crate) fn record() -> Value {
    json!({"metadata":{"identifier":"abc","title":"Ocean","date":"1930-01-01","mediatype":"movies"},"files":[
        {"name":"abc_archive.torrent","format":"Archive BitTorrent","size":RAW.len(),"sha1":sha(RAW)},
        {"name":"Ocean.mp4","source":"original","height":720,"length":1600.0,"size":"2000000","sha1":"a".repeat(40)}
    ],"d1":"ia123.us.archive.org","d2":"dn123.us.archive.org","server":"bad.example.org","dir":"/4/items/abc"})
}
fn series() -> Value {
    json!({"kind":"series","season":1,"title":"Ocean","year":1930,"ref":"tvmaze:12","_discTarget":2})
}
pub(crate) fn job() -> Value {
    json!({"tag":"af-1","_expected":"b".repeat(40),"n":1,"url":link("abc"),"_file":{"path":"abc/Ocean.mp4","size":2,"sha1":sha(b"ok")}})
}

#[test]
fn accepts_only_public_records_with_matching_identifiers() {
    assert!(!public(&Value::Null));
    for flag in [json!(false), json!("false"), json!("0")] {
        assert!(public(&json!({"private":flag})));
    }
    assert!(!public(&json!({"noindex":true})));
    assert!(!same(&json!({}), &doc()));
    assert!(same(&show(), &json!({"TMDB-ID":12})));
    assert_eq!(episode(&show(), ""), None);
    assert_eq!(metadata("a..b"), Err(INVALID));
    for (key, bad) in [
        ("/is_dark", json!(true)),
        ("/metadata/noindex", json!("1")),
        ("/metadata/identifier", json!("xyz")),
        ("/metadata/mediatype", json!("audio")),
        ("/files", json!([])),
    ] {
        let mut data = record();
        if let Some(k) = key.strip_prefix("/metadata/") {
            data["metadata"][k] = bad;
        } else {
            data[&key[1..]] = bad;
        }
        with_http(
            move |_| reply(data.clone()),
            || assert_eq!(metadata("abc"), Err(INVALID), "{key}"),
        );
    }
    for bad in ["https://x/download/abc/abc_archive.torrent", &link("a..b")] {
        assert_eq!(root(&json!({"url":bad})), Err(INVALID));
    }
}

#[test]
fn rejects_metadata_mismatches_before_selecting_files() {
    let mut row = show();
    row["year"] = json!(0);
    assert!(item(&row, &doc(), &record()).is_none());
    for (k, v) in [
        ("identifier", json!("xyz")),
        ("private", json!(true)),
        ("tmdb_id", json!(11)),
        ("year", json!(1931)),
    ] {
        let mut d = doc();
        d[k] = v;
        assert!(item(&show(), &d, &record()).is_none(), "{k}");
    }
    for (k, v) in [("identifier", ".."), ("date", "1931"), ("title", "Other")] {
        let mut r = record();
        r["metadata"][k] = json!(v);
        assert!(item(&show(), &doc(), &r).is_none(), "{k}");
    }
    for (k, v) in [("private", json!(true)), ("format", json!("unknown"))] {
        let mut r = record();
        r["files"][0][k] = v;
        assert!(item(&show(), &doc(), &r).is_none());
    }
}

#[test]
fn rejects_unsafe_files_and_invalid_media_attributes() {
    for bad in [
        ".Ocean.mp4",
        &format!("{}.mp4", "o".repeat(245)),
        "a/Ocean.mp4",
        "Ocean\n.mp4",
        "Other.mp4",
        "Ocean.vob",
    ] {
        let mut r = record();
        r["files"][1]["name"] = json!(bad);
        assert!(item(&show(), &doc(), &r).is_none(), "{bad}");
    }
    for (key, v) in [
        ("tmdb_id", json!(42)),
        ("private", json!(true)),
        ("source", json!("derivative")),
        ("height", json!(5)),
        ("size", json!(0)),
        ("length", json!(59)),
        ("sha1", json!("short")),
    ] {
        let mut r = record();
        r["files"][1][key] = v;
        assert!(item(&show(), &doc(), &r).is_none(), "{key}");
    }
}

#[test]
fn selects_highest_valid_resolution_only_from_related_derivatives() {
    let mut r = record();
    let mut derivative = r["files"][1].clone();
    derivative["height"] = json!(1080);
    derivative["name"] = json!("Ocean.mkv");
    derivative["source"] = json!("derivative");
    derivative["original"] = json!("Ocean.mp4");
    r["files"].as_array_mut().unwrap().push(derivative);
    let mut smaller = r["files"][2].clone();
    smaller["height"] = json!(480);
    smaller["name"] = json!("Ocean.mov");
    r["files"].as_array_mut().unwrap().push(smaller);
    assert_eq!(
        item(&show(), &doc(), &r).unwrap()["_file"]["path"],
        "abc/Ocean.mkv"
    );
    r["files"][2]["original"] = json!("Other.mp4");
    assert!(item(&show(), &doc(), &r).is_none());
    r["files"][2]["source"] = json!("unknown");
    assert!(item(&show(), &doc(), &r).is_none());
}

#[test]
fn allows_only_unambiguous_single_disc_first_season_images() {
    assert!(!disc_title(&series(), "Ocean DVD"));
    with_env(&[("VIDEO_DVD_EPISODES", "1")], || {
        assert!(!disc_title(&show(), "Ocean DVD"));
        let mut other = series();
        other["season"] = json!(2);
        assert!(!disc_title(&other, "Ocean DVD"));
        for bad in ["Ocean", "DVD", "Ocean DVD vol 1", "Other DVD"] {
            assert!(!disc_title(&series(), bad));
        }
        let mut d = doc();
        d["title"] = json!("Ocean DVD");
        let mut r = record();
        r["metadata"]["title"] = d["title"].clone();
        r["files"][1]["name"] = json!("Ocean.iso");
        r["files"][1]["format"] = json!("ISO Image");
        let result = item(&series(), &d, &r).unwrap();
        assert_eq!(result["n"], 2);
        assert_eq!(result["_disc"], true);
        for (key, v) in [
            ("name", json!("Ocean.mkv")),
            ("name", json!("Other.iso")),
            ("format", json!("other")),
            ("size", json!(10_u64 << 30)),
        ] {
            let mut bad = r.clone();
            bad["files"][1][key] = v;
            assert!(item(&series(), &d, &bad).is_none(), "{key}");
        }
        r["files"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name":"Other.vob"}));
        assert!(item(&series(), &d, &r).is_none());
    })
}

#[test]
fn search_skips_unsafe_queries_and_unusable_results() {
    for row in [
        json!({}),
        json!({"year":1930,"kind":"anime"}),
        json!({"kind":"series","year":1930,"title":"a\"b"}),
    ] {
        assert_eq!(search(&row), Ok(vec![]));
    }
    with_http(
        |req| match req.url().path() {
            "/advancedsearch.php" => {
                let q = req.url().query_pairs().find(|(k, _)| k == "q").unwrap().1;
                assert_eq!(q, "mediatype:movies AND year:1930 AND (title:\"Ocean\")");
                reply(
                    json!({"response":{"docs":[{"title":"Other"},{"title":"Ocean","identifier":".."},{"title":"Ocean","identifier":"abc","year":1940},doc()]}}),
                )
            }
            "/metadata/abc" => reply(record()),
            _ => panic!("unexpected {req:?}"),
        },
        || {
            assert_eq!(
                search(&show()).unwrap(),
                [item(&show(), &doc(), &record()).unwrap()]
            )
        },
    );
}

#[test]
fn torrent_validates_length_and_digest_before_rebuilding_web_seeds() {
    for mode in [
        "valid",
        "wrong_digest",
        "wrong_size",
        "duplicate",
        "private",
        "format",
    ] {
        let mut data = record();
        match mode {
            "duplicate" => {
                let d = data["files"][0].clone();
                data["files"].as_array_mut().unwrap().push(d)
            }
            "format" => data["files"][0]["format"] = json!("not torrent"),
            "private" => data["files"][0]["noindex"] = json!(true),
            "wrong_digest" => data["files"][0]["sha1"] = json!("c".repeat(40)),
            "wrong_size" => data["files"][0]["size"] = json!(123),
            _ => {}
        }
        with_http(
            move |req| match req.url().host_str().unwrap() {
                "archive.org" => reply(data.clone()),
                "dn123.us.archive.org" => Err("offline"),
                "ia123.us.archive.org" => {
                    assert_eq!(req.url().path(), "/4/items/abc/abc_archive.torrent");
                    Ok(axum::http::Response::new(RAW.to_vec()).into())
                }
                _ => panic!("unexpected {req:?}"),
            },
            || {
                let result = torrent(&job());
                if mode == "valid" {
                    let bytes = result.unwrap();
                    assert_eq!(downloads::info_bytes(&bytes), downloads::info_bytes(RAW));
                    let body = String::from_utf8(bytes).unwrap();
                    assert!(body.contains("https://ia123.us.archive.org/4/items/"));
                    assert!(!body.contains("bad.example"));
                } else {
                    assert_eq!(result, Err(INVALID), "{mode}");
                }
            },
        );
    }
}

#[test]
fn disc_space_reserves_both_the_image_and_extraction_space() {
    assert_eq!(space(&json!({"_file":{"size":0}})), Err(INVALID));
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let stage = root.join("stage");
    let series = root.join("series");
    assert_eq!(available(&stage), Err(INVALID));
    for dir in [&stage, &series] {
        fs::create_dir(dir).unwrap();
        fs::write(dir.join(".media-subscriptions-root"), []).unwrap();
    }
    with_env(
        &[
            ("STAGE", stage.to_str().unwrap()),
            ("SERIES_LIBRARY", series.to_str().unwrap()),
            ("MIN_GIB", "0"),
        ],
        || {
            assert_eq!(space(&job()), Ok(()));
            with_env(&[("MIN_GIB", "18446744073709551615")], || {
                assert_eq!(space(&job()), Err("光盘提取空间不足"))
            });
        },
    );
}

fn task() -> Value {
    json!({"hash":"b".repeat(40),"tags":"af-1","save_path":"/stage/af-1","state":"stoppedDL","progress":0,"downloaded":0})
}
fn files() -> Value {
    json!([{"index":0,"name":"abc/other.txt","priority":1,"progress":0,"size":5},{"index":1,"name":"abc/Ocean.mp4","priority":0,"progress":0,"size":2}])
}
fn with_qb(test: impl FnOnce(&Qb)) {
    with_env(
        &[("QB_STAGE", "/stage"), ("QB_URL", "http://downloader.test")],
        || test(&Qb::connect(1).unwrap()),
    );
}

#[test]
fn rejects_unsafe_paths_indices_and_progress() {
    for name in [
        "other/Ocean.mp4",
        "abc/a:b",
        "abc/\na.mp4",
        "abc//file",
        "abc/./file",
    ] {
        assert!(!safe("abc", name));
    }
    for (key, value) in [("index", 0), ("priority", 3), ("progress", 1)] {
        let mut list = files();
        list[1][key] = json!(value);
        assert!(table("abc", list.as_array().unwrap()).is_err());
    }
    with_qb(|qb| {
        for (key, bad) in [
            ("path", json!("../a")),
            ("path", json!("abc/a.txt")),
            ("size", json!(0)),
            ("sha1", json!("x")),
        ] {
            let mut j = job();
            j["_file"][key] = bad;
            assert_eq!(prepare(qb, &j, &task()), Err(INVALID));
        }
        for (key, value) in [
            ("state", json!("downloading")),
            ("progress", json!(0.5)),
            ("downloaded", json!(1)),
        ] {
            let mut t = task();
            t[key] = value;
            with_http(
                move |_| reply(json!([t])),
                || assert_eq!(prepare(qb, &job(), &task()), Err(INVALID)),
            );
        }
    });
}

#[test]
fn changes_only_priorities_verified_across_stopped_task_snapshots() {
    with_qb(|qb| {
        for mode in ["empty", "stale", "size", "stuck", "success"] {
            let mut list = files();
            if mode == "empty" {
                list = json!([]);
            }
            if mode == "size" {
                list[1]["size"] = json!(3);
            }
            with_http(
                move |req| match req.url().path() {
                    "/api/v2/torrents/info" => reply(json!([task()])),
                    "/api/v2/torrents/files" => reply(list.clone()),
                    "/api/v2/torrents/filePrio" => {
                        let raw = req.body().unwrap().as_bytes().unwrap();
                        let form = std::str::from_utf8(raw).unwrap();
                        if list[1]["priority"] == 0 {
                            assert!(form.ends_with("id=1&priority=1"));
                            if mode != "stuck" {
                                list[1]["priority"] = json!(1);
                            }
                            if mode == "stale" {
                                list[0]["size"] = json!(7);
                            }
                        } else {
                            assert!(form.ends_with("id=0&priority=0"));
                            list[0]["priority"] = json!(0);
                        }
                        reply(Value::Null)
                    }
                    _ => panic!("unexpected {req:?}"),
                },
                || {
                    let expected = match mode {
                        "empty" | "stuck" => Ok(false),
                        "success" => Ok(true),
                        _ => Err(INVALID),
                    };
                    assert_eq!(prepare(qb, &job(), &task()), expected, "{mode}");
                },
            );
        }
    });
}

#[test]
fn verifies_receipt_path_episode_length_hash_and_stable_identity() {
    let tmp = tempfile::tempdir().unwrap();
    let base = &tmp.path().canonicalize().unwrap();
    let path = base.join("abc/Ocean.mp4");
    let mut j = job();
    assert_eq!(
        verify_contents(&path, &j["_file"], &json!([])),
        Err(INVALID)
    );
    assert_eq!(verify_contents(base, &j["_file"], &json!([])), Err(INVALID));
    fs::create_dir(base.join("abc")).unwrap();
    fs::write(&path, b"ok").unwrap();
    assert_eq!(verify(&show(), &j, &path, base), Ok(()));
    let mut stale = delivery::identity(&path).unwrap();
    stale[3] = json!(0);
    assert_eq!(verify_contents(&path, &j["_file"], &stale), Err(INVALID));
    assert_eq!(verify(&show(), &j, base, base), Err(INVALID));
    assert_eq!(verify(&series(), &j, &path, base), Err(INVALID));
    fs::write(&path, b"no").unwrap();
    assert_eq!(verify(&show(), &j, &path, base), Err(INVALID));
    fs::write(&path, b"bad").unwrap();
    assert_eq!(verify(&show(), &j, &path, base), Err(INVALID));
    j["_file"]["path"] = json!("../abc/Ocean.mp4");
    assert_eq!(verify(&show(), &j, &path, base), Err(INVALID));
}

#[test]
fn disc_receipts_require_opt_in_valid_size_and_matching_title() {
    let tmp = tempfile::tempdir().unwrap();
    let base = &tmp.path().canonicalize().unwrap();
    let path = base.join("abc/Ocean.iso");
    fs::create_dir(base.join("abc")).unwrap();
    fs::write(&path, b"ok").unwrap();
    let mut j = job();
    j["_disc"] = json!(true);
    j["_file"]["path"] = json!("abc/Ocean.iso");
    assert!(!disc_path(&j, &path));
    j["kind"] = json!("series");
    assert!(!disc_path(&j, &path));
    with_env(&[("VIDEO_DVD_EPISODES", "1")], || {
        assert!(!disc_path(&j, Path::new("Ocean.mp4")));
        assert_eq!(verify(&series(), &j, &path, base), Ok(()));
        assert_eq!(verify(&show(), &j, &path, base), Err(INVALID));
        with_qb(|qb| {
            with_http(
                |req| {
                    if req.url().path().ends_with("/info") {
                        reply(json!([task()]))
                    } else {
                        reply(json!([]))
                    }
                },
                || assert_eq!(prepare(qb, &j, &task()), Ok(false)),
            )
        });
        j["_file"]["size"] = json!(0);
        assert!(!disc_path(&j, &path));
    })
}

#[test]
fn retries_only_transient_archive_search_failures() {
    let mut retry = false;
    with_http(
        move |_| {
            if std::mem::replace(&mut retry, true) {
                Err("请求过于频繁，请稍后再试")
            } else {
                Err("来源暂时不可用")
            }
        },
        || assert_eq!(search(&show()), Err("请求过于频繁，请稍后再试")),
    );
    let mut first = true;
    with_http(
        move |_| {
            if std::mem::take(&mut first) {
                return Err("来源暂时不可用");
            }
            reply(json!({"response":{"docs":[]}}))
        },
        || assert_eq!(search(&show()), Ok(vec![])),
    );
    with_http(
        |_| Err("来源暂时不可用"),
        || {
            assert_eq!(
                search(&show()),
                Err("Internet Archive 检索连接失败，已重试一次")
            )
        },
    );
    let mut called = false;
    with_http(
        move |_| {
            assert!(!std::mem::replace(&mut called, true));
            Err("请求过于频繁，请稍后再试")
        },
        || assert_eq!(search(&show()), Err("请求过于频繁，请稍后再试")),
    );
}
