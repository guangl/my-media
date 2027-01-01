use super::{Activity, activities, summary};
use crate::{s, support::with_env, tests::service};
use serde_json::{Value, json};
use std::sync::Arc;
use tempfile::tempdir;

#[test]
fn errors_win_in_either_order_and_completed_jobs_do_not_mask_downloads() {
    let jobs = json!({
        "a":{"key":"first","state":"异常"}, "b":{"key":"first","state":"排队"},
        "c":{"key":"last","state":"排队"}, "d":{"key":"last","state":"异常"},
        "e":{"key":"running","state":"排队"}, "f":{"key":"running","state":"完成"},
        "g":{"key":"idle","state":"取消"}, "h":{"key":"idle","state":"完成"}
    });
    let states = activities(&jobs);
    assert!(states["first"] == Activity::Failed);
    assert!(states["last"] == Activity::Failed);
    assert!(states["running"] == Activity::Downloading);
    assert!(!states.contains_key("idle"));

    let failures = json!({
        "a":{"key":"k","state":"异常","at":4,"n":2,"error":"下载器报告任务异常","transferDetail":"qBittorrent · 下载文件缺失"},
        "b":{"key":"k","state":"异常","at":3,"n":1,"error":"旧任务"},
        "c":{"key":"k","state":"异常","at":5,"error":"  "},
        "d":{"key":"k","state":"异常","at":6,"kind":"av","error":"私密任务"},
        "e":{"key":"k","state":"异常","at":7,"_legacyShow":{},"error":"旧订阅"},
        "f":{"key":"k","state":"完成","at":8,"error":"已恢复"},
        "g":{"key":"m","state":"异常","n":1,"error":"下载目录尚未同步"},
        "h":{"key":"a","state":"异常","error":"未找到任务"},
    });
    let states = activities(&failures);
    let anime = json!({"kind":"anime"});
    let info = json!({"have":[1],"warnings":["蜜柑 · 来源 HTTP 503"]});
    let row = summary("k", &anime, &info, &states, false);
    assert_eq!(row["status"], "异常");
    assert_eq!(row["hint"], "第 2 集 · qBittorrent · 下载文件缺失");
    assert_eq!(row["warnings"], info["warnings"]);
    assert_eq!(
        summary("a", &anime, &info, &states, false)["hint"],
        "未找到任务"
    );
    assert_eq!(
        summary("m", &json!({"kind":"movie"}), &Value::Null, &states, false)["hint"],
        "下载目录尚未同步"
    );
}

#[test]
fn summary_distinguishes_release_download_pause_and_completion() {
    let future = json!({"kind":"movie","enabled":true,"releaseDate":"2999-01-01"});
    let movie = json!({"kind":"movie","title":"A","enabled":true});
    let series = json!({"kind":"series","season":2});
    let paused = json!({"kind":"movie","enabled":false});
    let error = json!({"x":{"key":"k","state":"异常"}});
    let downloading = json!({"x":{"key":"k","state":"排队"}});
    let empty = json!({});
    for (show, info, jobs, status, progress, hint) in [
        (
            &future,
            json!({}),
            &empty,
            "待发行",
            "2999-01-01 发行",
            "发行日起",
        ),
        (
            &future,
            json!({}),
            &error,
            "异常",
            "等待入库",
            "未记录具体失败原因",
        ),
        (
            &future,
            json!({"finished":true,"available":true}),
            &empty,
            "已完成",
            "已入库",
            "已确认",
        ),
        (
            &movie,
            json!({}),
            &downloading,
            "下载中",
            "等待入库",
            "完成后",
        ),
        (
            &movie,
            json!({"errors":["error"]}),
            &empty,
            "异常",
            "等待入库",
            "error",
        ),
        (
            &series,
            json!({"errors":["无法核实该季已播集数，稍后再试"]}),
            &empty,
            "异常",
            "等待检查",
            "暂停本次匹配",
        ),
        (
            &series,
            json!({"finished":true,"have":[1]}),
            &empty,
            "已完成",
            "已入库 1 集",
            "按本季",
        ),
        (
            &paused,
            json!({"progressLabel":"A"}),
            &empty,
            "已暂停",
            "A",
            "恢复订阅",
        ),
    ] {
        let view = summary("k", show, &info, &activities(jobs), false);
        assert_eq!(view["status"], status);
        assert_eq!(view["progress"], progress);
        assert!(s(&view["hint"]).contains(hint), "{view}");
    }
    let disabled = summary(
        "k",
        &json!({"kind":"movie","enabled":false}),
        &empty,
        &activities(&empty),
        false,
    );
    assert_eq!(disabled["status"], "已暂停");
}

#[test]
fn hints_explain_missing_episodes_and_preview_results() {
    let anime = json!({"kind":"anime"});
    let series = json!({"kind":"series"});
    let movie = json!({"kind":"movie"});
    for (show, info, preview, hint) in [
        (
            &anime,
            json!({"errors":["", "来源 1 · 来源 HTTP 503"]}),
            false,
            "来源 1 · 来源 HTTP 503",
        ),
        (
            &anime,
            json!({"errors":["等待可用下载器"],"retryAt":0}),
            false,
            "等待可用下载器，0 秒后重新检查",
        ),
        (
            &anime,
            json!({"retryAt":0}),
            false,
            "等待下载空位，0 秒后重新检查",
        ),
        (&anime, json!({"gaps":[1]}), false, "第 1 集"),
        (
            &anime,
            json!({"gaps":[1,2,3,4,5,6,7,8,9],"backfillPending":true}),
            true,
            "8 等",
        ),
        (&movie, json!({}), true, "模拟检查"),
        (&movie, json!({}), false, "等待调度"),
        (
            &series,
            json!({"at":1,"matches":[1]}),
            true,
            "模拟匹配到 1 集",
        ),
        (&movie, json!({"at":1,"matches":[1]}), true, "模拟匹配成功"),
        (&series, json!({"at":1}), true, "暂无确认"),
        (
            &series,
            json!({"at":1,"aired":[1],"gaps":[1]}),
            false,
            "暂未匹配到",
        ),
        (
            &series,
            json!({"at":1,"aired":[1],"gaps":[1],"selected":true}),
            false,
            "待补第 1 集",
        ),
        (
            &series,
            json!({"at":1,"aired":[1],"gaps":[1],"backfillPending":true}),
            false,
            "待补第 1 集",
        ),
        (
            &series,
            json!({"at":1,"aired":[1],"gaps":[1,2,3,4,5,6,7]}),
            true,
            "等 7",
        ),
        (&series, json!({"at":1,"aired":[1]}), false, "已跟上"),
        (&movie, json!({"at":1}), true, "模拟未找到"),
        (&movie, json!({"at":1,"selected":true}), false, "等待提交"),
        (&movie, json!({"at":1}), false, "尚未找到"),
    ] {
        let view = summary("k", show, &info, &activities(&Value::Null), preview);
        assert!(s(&view["hint"]).contains(hint), "{view}");
    }
    let info = json!({"have":[1],"gaps":[3],"displayTotal":4});
    assert_eq!(
        summary("k", &anime, &info, &activities(&Value::Null), false)["progress"],
        "1 / 4 集"
    );
}

#[test]
fn snapshot_limits_private_records_and_projects_people_and_sources() {
    let temp = tempdir().unwrap();
    let app = service(&temp, false, true);
    let mut st = app.read();
    st["people"] =
        json!({"a":{"kind":"av","name":"Person","secret":"hidden"},"b":{"kind":"movie"}});
    st["shows"] = json!({"a":{"kind":"av"},"b":{"kind":"anime"},"c":{"kind":"movie"}});
    st["jobs"] = json!({"a":{"key":"a","error":"hidden"},"other":{"kind":"av","key":"c"},"anonymous":{"key":"a","kind":"movie","title":"hidden"},"b":null});
    st["seen"]["b"] = json!(42);
    st["history"]["b"] = json!({"1":{}});
    st["avSource"] = json!("torrents-csv");
    app.commit(&st).unwrap();
    with_env(&[("AV_SOURCE", "multi")], || {
        assert!(app.snapshot(&json!({}))["avSource"].is_null());
        assert_eq!(super::av_mode(&st), "multi");
        with_env(
            &[
                ("AV_LIBRARY", "/private"),
                ("VIDEO_SEASON_PACKS", "1"),
                ("VIDEO_INTERNET_ARCHIVE", "1"),
            ],
            || {
                assert_eq!(super::av_mode(&st), "torrents-csv");
                let view = app.snapshot(&json!({"_credits":true}));
                assert_eq!(view["people"].as_array().unwrap().len(), 1);
                assert!(view["shows"].get("a").is_none());
                assert!(view["jobs"].get("a").is_none());
                assert!(view["sources"].get("av").is_none());
                assert_eq!(view["kinds"], json!(["anime", "movie", "series"]));
                assert!(s(&view["sources"]["series"]).contains("Anime Garden"));
                assert!(s(&view["sources"]["movie"]).contains("Internet Archive"));
                assert!(!view.to_string().contains("hidden"));
                assert_eq!(view["seen"]["b"], 42);
                assert_eq!(view["history"]["b"], st["history"]["b"]);
                assert!(view["jobs"].get("other").is_none());
            },
        );
    });
    let public_temp = tempdir().unwrap();
    let public = service(&public_temp, false, false);
    public.commit(&st).unwrap();
    let view = public.snapshot(&json!({}));
    assert_eq!(view["people"], json!([{"kind":"movie","key":"b"}]));
}

#[test]
fn readiness_needs_consistent_job_ownership_path_url_and_identity() {
    let temp = tempdir().unwrap();
    let app = service(&temp, true, false);
    let mut st = app.read();
    st["shows"]["k"] = json!({"kind":"movie"});
    st["jobs"]["t"] =
        json!({"kind":"movie","tag":"t","key":"k","state":"完成","n":1,"path":"x","url":"url"});
    st["history"]["k"]["1"] = json!({"device":1,"identity":[2,3,4],"path":"x","url":"url"});
    st["history"]["k"]["1"]["_organized"] = json!("灯塔.mkv");
    app.commit(&st).unwrap();
    let lock = app.writer.lock().unwrap();
    assert!(app.organized_paths().is_none());
    drop(lock);
    let index = app.organized_paths().unwrap();
    assert!(Arc::ptr_eq(&index, &app.organized_paths().unwrap()));
    let version = "1:2:3:0:4:5:0:0";
    assert!(index.contains("/media", "/media/灯塔.mkv", version));
    assert!(!index.contains("/media", "/media/其他.mkv", version));
    assert!(!index.contains("/media", "/elsewhere/灯塔.mkv", version));
    assert!(!index.contains("/media", "/media/灯塔.mkv", "1:2:3:0:5:5:0:0"));
    assert!(!index.contains("/media", "/media/灯塔.mkv", "bad"));
    let mut changed = st.clone();
    changed["history"]["k"]["1"]["_organized"] = json!("新版.mkv");
    app.commit(&changed).unwrap();
    let new = app.organized_paths().unwrap();
    assert!(!new.contains("/media", "/media/灯塔.mkv", version));
    assert!(new.contains("/media", "/media/新版.mkv", version));
    assert!(index.contains("/media", "/media/灯塔.mkv", version));
    app.commit(&st).unwrap();
    let request = json!({"_readiness":true});
    assert_eq!(
        app.snapshot(&request)["_deliveries"]["t"],
        json!([1, 2, 3, 4])
    );
    for (field, bad) in [
        ("tag", json!("other")),
        ("kind", json!("series")),
        ("kind", json!("anime")),
        ("path", json!("y")),
        ("url", json!("diff")),
        ("state", json!("取消")),
    ] {
        let mut invalid = st.clone();
        invalid["jobs"]["t"][field] = bad;
        app.commit(&invalid).unwrap();
        assert_eq!(app.snapshot(&request)["_deliveries"], json!({}), "{field}");
    }
    for (field, bad) in [
        ("url", json!("")),
        ("path", json!("")),
        ("device", json!(-1)),
        ("identity", json!([1])),
        ("identity", json!([1, 0, 2])),
    ] {
        let mut invalid = st.clone();
        invalid["history"]["k"]["1"][field] = bad;
        app.commit(&invalid).unwrap();
        assert_eq!(app.snapshot(&request)["_deliveries"], json!({}), "{field}");
    }
}

#[test]
fn subscription_downloaders_follow_current_transfer_without_exposing_checkpoints() {
    let temp = tempdir().unwrap();
    let app = service(&temp, true, false);
    let mut st = app.read();
    st["shows"]["k"] = json!({"kind":"anime"});
    st["jobs"] = json!({
        "qb":{"key":"k","tag":"qb","_expected":"secret"},
        "xl":{"key":"k","tag":"xl","_expected":"secret","_xl":{"id":"secret"}},
        "xl_only":{"key":"k","tag":"xl_only","_xl":{"id":"secret"}},
        "old":{"key":"k","tag":"old"},
        "legacy":{"key":"k","tag":"legacy","_legacyShow":{},"_expected":"secret"}
    });
    app.commit(&st).unwrap();
    for compact in [true, false] {
        let view = app.snapshot(&json!({"compact":compact}));
        let jobs = &view["jobs"];
        assert_eq!(jobs["qb"]["downloader"], "qBittorrent");
        assert_eq!(jobs["xl"]["downloader"], "迅雷");
        assert_eq!(jobs["xl_only"]["downloader"], "迅雷");
        assert!(jobs["old"].get("downloader").is_none());
        assert!(jobs["legacy"].get("downloader").is_none());
        assert!(!jobs.to_string().contains("secret"));
    }
}

#[test]
fn compact_details_select_a_single_owner_and_hide_nested_receipt_devices() {
    let temp = tempdir().unwrap();
    let app = service(&temp, true, false);
    let mut st = app.read();
    st["shows"] = json!({"a":{"kind":"anime","total":2},"m":{"kind":"movie"},"b":{"kind":"anime"}});
    st["status"]["a"] = json!({"warnings":["蜜柑 · 来源 HTTP 503"],"have":[1]});
    st["status"]["b"] = json!({"warnings":["来源 1 · 来源 HTTP 503"],"have":[],"gaps":[2]});
    st["history"] = json!({"a":{"2":{"device":1,"previous":{"device":2,"path":"prior"}}},"b":[]});
    st["jobs"] = json!({"t":{"key":"a","tag":"t","n":2,"title":"Show","path":"name"},"u":{"key":"m","tag":"u","n":1}});
    app.commit(&st).unwrap();
    let view = app.snapshot(&json!({"key":"a","compact":true}));
    for compact in [true, false] {
        let snapshot = app.snapshot(&json!({"compact":compact}));
        let item = |key: &str| {
            snapshot["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["id"] == key)
                .unwrap()
        };
        assert_eq!(item("a")["status"], "下载中");
        assert_eq!(item("a")["progress"], "1 / 2 集");
        assert_eq!(item("a")["warnings"], st["status"]["a"]["warnings"]);
        assert_eq!(item("b")["status"], "待补齐");
        assert_eq!(item("b")["hint"], "缺少第 2 集");
        assert_eq!(item("b")["warnings"], st["status"]["b"]["warnings"]);
        assert!(item("m").get("warnings").is_none());
    }
    assert_eq!(view["detail"]["key"], "a");
    assert_eq!(view["jobs"]["t"]["n"], 2);
    assert_eq!(view["jobs"]["t"]["title"], "Show");
    assert!(view["jobs"]["u"].get("n").is_none());
    let all = app.snapshot(&json!({"key":"missing"}));
    assert!(all.get("detail").is_none());
    assert_eq!(
        all["history"]["a"]["2"],
        json!({"previous":{"path":"prior"}})
    );
}
