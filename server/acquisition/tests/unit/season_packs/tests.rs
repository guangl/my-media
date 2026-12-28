use super::{aliases, check_space, check_submission, links, manifest, ready, search, select};
use crate::support::{reply, with_env, with_http};
use crate::{
    downloads::{Qb, tests::mounted, torrent_hash},
    model::busy,
    recovery, rows, s,
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    time::{Duration, SystemTime},
};

pub(crate) fn show() -> Value {
    json!({"kind":"series","ref":"tvmaze:42","title":"12.3","year":2018,"season":2,"total":2})
}

pub(super) fn data(names: &[&str]) -> Vec<u8> {
    let files = names
        .iter()
        .map(|x| format!("d6:lengthi1048576e4:pathl{}:{x}ee", x.len()))
        .collect::<String>();
    format!("d4:infod5:filesl{files}e4:name6:Season12:piece lengthi8388608e6:pieces20:12345678901234567890ee").into_bytes()
}

fn parse(names: &[&str]) -> Option<Value> {
    let b = data(names);
    manifest::parse(&b, &torrent_hash(&b)?, &show(), &["12.3: Some Name".into()])
}

#[test]
fn requires_verified_alias_and_independent_magnet() {
    let mut doc = json!({"id":42,"name":"12.3","language":"Japanese","premiered":"2018-01-01","_embedded":{"akas":[{"name":"12.3-架空の話","country":{"code":"JP"}},{"name":"12.3: Some Name"},{"name":"12.3 Season II"}]}});
    assert_eq!(
        aliases(&show(), &doc, 42),
        ["12.3-架空の話", "12.3: Some Name"]
    );
    doc["id"] = json!(41);
    assert!(aliases(&show(), &doc, 42).is_empty());
    let hash = "1234567890abcdef1234567890abcdef12345678";
    let html = format!(r#"href="/torrent/2025/02/02/{hash}.torrent""#);
    let mut garden = json!({"resources":[{"type":"日剧","title":"【合集】","magnet":format!("magnet:?xt=urn:btih:{hash}")}]});
    assert_eq!(links(&garden, &html).len(), 1);
    assert!(links(&garden, &html.replace(hash, &"a".repeat(40))).is_empty());
    garden["resources"][0]["title"] = json!("特别篇合集");
    assert!(links(&garden, &html).is_empty());
}

#[test]
fn rejects_mixed_seasons_duplicates_samples_and_unpaired_subtitles() {
    let one = "12.3.Some.Name.S02EP01.mkv";
    let two = "12.3.Some.Name.S02EP02.mkv";
    assert!(parse(&[one, two]).is_some());
    for bad in [
        "12.3.Some.Name.S01EP02.mkv",
        "12.3.Some.Name.S02EP01.mp4",
        "12.3.Some.Name.S02EP02.sample.mkv",
        "12.3.Other.S02EP02.mkv",
        "../12.3.Some.Name.S02EP02.mkv",
    ] {
        assert!(parse(&[one, bad]).is_none(), "{bad}");
    }
    for bad in ["SP.mkv", "other.srt", "post.exe", "../bad.srt"] {
        assert!(parse(&[one, two, bad]).is_none())
    }
    assert!(manifest::parse(&data(&[one, two]), &"a".repeat(40), &show(), &[]).is_none());
}

#[test]
fn reserves_once_and_delivers_only_the_matching_subtitles() {
    let names = [
        "12.3.Some.Name.S02EP01.mkv",
        "12.3.Some.Name.S02EP02.mkv",
        "12.3.Some.Name.S02EP01.Cht.srt",
        "12.3.Some.Name.S02EP02.Eng.srt",
    ];
    let pack = parse(&names).unwrap();
    let job = json!({"_pack":pack,"n":1,"_episodes":[1,2],"hash":pack["digest"],"key":"show","state":"downloading"});
    let state = json!({"jobs":{"parent":job}});
    assert_eq!(busy(&state, "show"), [1, 2]);
    assert!(recovery::capacity(&state));
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join(s(&pack["root"]));
    fs::create_dir(&folder).unwrap();
    let paths = names
        .iter()
        .map(|name| {
            let path = folder.join(name);
            File::create(&path).unwrap().set_len(1048576).unwrap();
            path
        })
        .collect::<Vec<_>>();
    let mut selected = paths.clone();
    select(&show(), &job, temp.path(), &mut selected).unwrap();
    assert_eq!(selected, [paths[0].clone(), paths[2].clone()]);
    File::create(&paths[3]).unwrap();
    assert!(select(&show(), &job, temp.path(), &mut paths.clone()).is_err());
    assert_eq!(rows(&job["_episodes"]).len(), 2);
}

pub(crate) fn doc() -> Value {
    json!({"id":42,"name":"12.3","language":"Japanese","premiered":"2018-01-01","_embedded":{"akas":[{"name":"架空の話","country":{"code":"JP"}},{"name":"12.3: Some Name"},{"name":"Other","country":{"code":"US"}},{"name":"z".repeat(121)}]}})
}
pub(crate) fn sample() -> Vec<u8> {
    data(&["12.3.Some.Name.S02EP01.mkv", "12.3.Some.Name.S02EP02.mp4"])
}

#[test]
fn searches_only_for_verified_japanese_shows() {
    let mut row = show();
    assert_eq!(aliases(&row, &doc(), 42), ["架空の話", "12.3: Some Name"]);
    for (k, v) in [
        ("language", "English"),
        ("premiered", "2019-01-01"),
        ("name", "Other"),
    ] {
        let mut bad = doc();
        bad[k] = json!(v);
        assert!(aliases(&row, &bad, 42).is_empty());
    }
    row["year"] = Value::Null;
    assert!(aliases(&row, &doc(), 42).is_empty());
    assert_eq!(search(&json!({"ref":"tmdb:42"})), Ok(None));
    with_env(&[("MYMEDIA_METADATA_URL", "https://example.test")], || {
        assert_eq!(search(&show()), Ok(None))
    });
    with_http(
        |_| reply(json!({})),
        || assert_eq!(search(&show()), Ok(None)),
    );
}

#[test]
fn checks_two_index_sources_before_accepting_the_manifest() {
    for outcome in ["missing", "invalid", "valid"] {
        let bytes = sample();
        let h = torrent_hash(&bytes).unwrap();
        let hash = h.clone();
        with_http(
            move |r| match r.url().host_str().unwrap() {
                "api.tvmaze.com" => reply(doc()),
                "api.animes.garden" => reply(json!({"resources":[
                    {"type":"电影","title":"合集"},
                    {"type":"日剧","title":"单集"},
                    {"type":"日剧","title":"全集","magnet":format!("magnet:?xt=urn:btih:{h}")}
                ]})),
                "share.xfsub.org" if r.url().path() == "/search.php" => Ok(
                    axum::http::Response::new(format!(r#"href="/torrent/2025/02/02/{h}.torrent""#))
                        .into(),
                ),
                "share.xfsub.org" => match outcome {
                    "missing" => Err("unavailable"),
                    "invalid" => reply(json!({})),
                    _ => Ok(axum::http::Response::new(bytes.clone()).into()),
                },
                _ => panic!("unexpected {r:?}"),
            },
            || match outcome {
                "missing" => assert_eq!(search(&show()), Err("整季种子暂时无法获取")),
                "invalid" => assert_eq!(search(&show()), Ok(None)),
                _ => {
                    let row = search(&show()).unwrap().unwrap();
                    assert_eq!(row["_episodes"], json!([1, 2]));
                    assert_eq!(row["size"], 2097152);
                    assert_eq!(row["_pack"]["digest"], hash);
                }
            },
        );
    }
}

#[test]
fn checks_digest_and_both_download_and_library_space() {
    let row = json!({"_pack":{"digest":"abcd"},"size":123});
    assert_eq!(check_submission(&json!({}), ""), Ok(()));
    assert!(check_submission(&row, "wrong").is_err());
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let series = root.join("series");
    let stage = root.join("stage");
    assert_eq!(check_space(&stage, 123), Err("无法核对整季下载空间"));
    for dir in [&stage, &series] {
        fs::create_dir(dir).unwrap();
        File::create(dir.join(".media-subscriptions-root")).unwrap();
    }
    with_env(
        &[
            ("STAGE", stage.to_str().unwrap()),
            ("SERIES_LIBRARY", series.to_str().unwrap()),
            ("MIN_GIB", "0"),
        ],
        || {
            assert_eq!(check_submission(&row, "abcd"), Ok(()));
            assert_eq!(
                check_submission(&json!({"_pack":{"digest":"abcd"},"size":u64::MAX}), "abcd"),
                Err("整季下载及入库空间不足")
            );
            assert_eq!(check_space(&stage, u64::MAX), Err("整季下载及入库空间不足"));
        },
    );
}

#[test]
fn rejects_changed_parent_missing_files_and_incomplete_or_duplicate_episodes() {
    let names = ["12.3.Some.Name.S02EP01.mkv", "12.3.Some.Name.S02EP02.mkv"];
    let pack = parse(&names).unwrap();
    let job = json!({"_pack":pack,"n":1,"_episodes":[1,2],"hash":pack["digest"]});
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Season");
    fs::create_dir(&dir).unwrap();
    let one = dir.join(names[0]);
    let two = dir.join(names[1]);
    let rejects = |row: &Value, mut paths: Vec<_>| {
        assert_eq!(
            select(&show(), row, tmp.path(), &mut paths),
            Err(manifest::INVALID)
        )
    };
    rejects(&job, vec![]);
    rejects(&job, vec![tmp.path().join(names[0]), two.clone()]);
    rejects(&job, vec![one.clone(), two.clone()]);
    File::create(&one).unwrap().set_len(1048576).unwrap();
    rejects(&job, vec![one.clone(), one.clone()]);
    let mut incomplete = job;
    incomplete["_pack"]["sizes"]
        .as_object_mut()
        .unwrap()
        .remove(names[1]);
    rejects(&incomplete, vec![one]);
}

#[test]
fn xunlei_requires_stable_final_names_and_all_sidecars_for_each_episode() {
    mounted(|_, base| {
        let names = [
            "12.3.Some.Name.S02EP01.mkv",
            "12.3.Some.Name.S02EP02.mkv",
            "12.3.Some.Name.S02EP01.Cht.srt",
        ];
        let pack = parse(&names).unwrap();
        let job = json!({"tag":"j","_xl":{},"_pack":pack,"n":1,"_episodes":[1,2],"hash":pack["digest"],"_partial":true});
        let stage = base.join("xl");
        let dir = stage.join("j/Season");
        fs::create_dir_all(&dir).unwrap();
        fs::write(stage.join(".media-subscriptions-root"), []).unwrap();
        let stamp = SystemTime::now() - Duration::from_secs(30);
        let write = |name: &str| {
            let file = File::create(dir.join(name)).unwrap();
            file.set_len(1048576).unwrap();
            file.set_modified(stamp).unwrap();
        };
        with_env(&[("XUNLEI_STAGE", stage.to_str().unwrap())], || {
            let qb = Qb::connect(1).unwrap();
            let check = || {
                ready(&show(), &job, &qb)
                    .unwrap()
                    .into_iter()
                    .collect::<Vec<_>>()
            };
            write(names[0]);
            let temporary = format!("{}.xltd", names[1]);
            write(&temporary);
            assert!(check().is_empty());
            write(names[2]);
            assert_eq!(check(), [1]);
            let mut paths = vec![dir.join(names[0]), dir.join(names[2]), dir.join(&temporary)];
            select(&show(), &job, &stage.join("j"), &mut paths).unwrap();
            assert_eq!(paths, [dir.join(names[0]), dir.join(names[2])]);
            write(names[1]);
            assert_eq!(check(), [1]);
            fs::remove_file(dir.join(temporary)).unwrap();
            assert_eq!(check(), [1, 2]);
            File::create(dir.join(names[0]))
                .unwrap()
                .set_len(1)
                .unwrap();
            assert_eq!(check(), [2]);
            assert!(select(&show(), &job, &stage.join("j"), &mut paths).is_err());
        });
    });
}

#[test]
fn filtered_replacement_validates_the_whole_manifest_but_needs_only_the_gap() {
    let names = [
        "12.3.Some.Name.S02EP01.mkv",
        "12.3.Some.Name.S02EP02.mkv",
        "12.3.Some.Name.S02EP02.Cht.srt",
    ];
    let pack = parse(&names).unwrap();
    let mut job = json!({"_pack":pack,"n":2,"_episodes":[2],"hash":pack["digest"]});
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("Season");
    fs::create_dir_all(&dir).unwrap();
    let mut paths = vec![dir.join(names[1]), dir.join(names[2])];
    for file in &paths {
        File::create(file).unwrap().set_len(1048576).unwrap();
    }
    assert!(select(&show(), &job, temp.path(), &mut paths).is_err());
    job["_wanted"] = json!([
        [format!("Season/{}", names[1]), 1048576],
        [format!("Season/{}", names[2]), 1048576]
    ]);
    select(&show(), &job, temp.path(), &mut paths).unwrap();
    assert_eq!(paths.len(), 2);
    job["n"] = json!(1);
    assert!(select(&show(), &job, temp.path(), &mut paths).is_err());
    job["n"] = json!(2);
    job["_episodes"] = json!([2, 2]);
    assert!(select(&show(), &job, temp.path(), &mut paths).is_err());
}

#[test]
fn reject_changed_manifest_names_and_stale_qb_file_tables() {
    let names = ["12.3.Some.Name.S02EP01.mkv", "12.3.Some.Name.S02EP02.mkv"];
    let pack = parse(&names).unwrap();
    for (name, size) in [
        ("../x", 1),
        ("x", 0),
        ("12.3.Some.Name.S02EP01.mp4", 100),
        ("12.3.Some.Name.S02EP01.exe", 1),
        ("orphan.zh.srt", 100),
    ] {
        let mut bad = pack.clone();
        bad["sizes"][name] = json!(size);
        assert!(super::groups(&show(), &bad).is_err());
    }
    let mut ambiguous = pack.clone();
    ambiguous["sizes"].as_object_mut().unwrap().remove(names[1]);
    ambiguous["sizes"]["12.3.Some.Name.S02EP01.S02EP02.mkv"] = json!(1);
    assert!(super::groups(&show(), &ambiguous).is_err());
    let job = json!({"tag":"j","_pack":pack,"n":1,"_episodes":[1,2],"hash":pack["digest"]});
    mounted(|_, base| {
        let qb = Qb::connect(1).unwrap();
        assert!(ready(&show(), &job, &qb).unwrap().is_empty());
        fs::create_dir_all(base.join("STAGE/j/Season")).unwrap();
        let row =
            json!({"name":format!("Season/{}",names[0]),"size":1048576,"progress":1,"priority":0});
        for list in [
            json!([row]),
            json!([row, row]),
            json!([{"name":"Wrong/a"}]),
            json!([{"name":row["name"]}]),
            json!([{"name":row["name"],"size":1}]),
        ] {
            with_http(
                move |_| reply(list.clone()),
                || assert!(ready(&show(), &job, &qb).is_err()),
            );
        }
        fs::create_dir(base.join("STAGE/j/Season").join(names[0])).unwrap();
        let list = json!([row,{"name":format!("Season/{}", names[1]),"size":1048576}]);
        with_http(
            move |_| reply(list.clone()),
            || assert!(ready(&show(), &job, &qb).unwrap().is_empty()),
        );
        for patch in [
            json!({"_episodes":[]}),
            json!({"_episodes":[0]}),
            json!({"_episodes":[1],"_xl":{}}),
        ] {
            let mut invalid = job.clone();
            invalid["_wanted"] = json!([]);
            crate::merge(&mut invalid, patch);
            assert!(manifest::verify(&show(), &invalid).is_err());
        }
    });
}

#[test]
fn refuses_mismatched_standby_before_changing_priorities() {
    mounted(|_, _| {
        let qb = Qb::connect(1).unwrap();
        let files = ["12.3.Some.Name.S02EP01.mkv", "12.3.Some.Name.S02EP02.mkv"];
        let pack = parse(&files).unwrap();
        let hash = s(&pack["digest"]);
        let job = json!({"_pack":pack,"_expected":hash,"_selectFeature":show(),"tag":"j","n":2,"_episodes":[2]});
        for change in [
            "missing", "digest", "ref", "season", "first", "range", "folder", "length",
        ] {
            let mut bad = job.clone();
            let mut list = json!([{"index":5,"priority":1,"name":format!("Season/{}",files[0]),"size":1048576},{"index":2,"priority":1,"name":format!("Season/{}",files[1]),"size":1048576}]);
            match change {
                "missing" => {
                    list.as_array_mut().unwrap().pop();
                }
                "digest" => bad["_pack"]["digest"] = json!("wrong"),
                "ref" | "season" => bad["_pack"][change] = json!("wrong"),
                "first" => bad["n"] = json!(1),
                "range" => bad["_episodes"] = json!([2, 3]),
                "folder" => list[0]["name"] = json!("Other/file.mkv"),
                _ => list[0]["size"] = json!(7),
            }
            let stopped = crate::downloads::tests::local_task("j", hash, "stoppedDL");
            with_http(
                move |r| match r.url().path() {
                    "/api/v2/torrents/info" => reply(json!([stopped])),
                    "/api/v2/torrents/files" => reply(list.clone()),
                    path => panic!("unexpected mutation {path}"),
                },
                || {
                    assert!(
                        crate::downloads::selection::prepare(&qb, &mut bad).is_err(),
                        "{change}"
                    )
                },
            );
        }
    });
}
