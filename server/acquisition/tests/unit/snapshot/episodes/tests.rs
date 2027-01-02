use super::detail;
use serde_json::json;

#[test]
fn one_special_has_no_phantom_first_episode() {
    let st = json!({"shows":{"a":{"kind":"anime","season":0,"total":1,"start":35,"end":35,
        "bgm":42,"feeds":[{"url":"https://anibt.net/rss/anime.xml?bgmId=42","offset":0}]}},
        "status":{"a":{"aired":[1],"have":[35]}}});
    let result = detail(&st, "a");
    assert_eq!(result["episodes"].as_array().unwrap().len(), 1);
    assert_eq!(result["episodes"][0]["number"], 35);
}

#[test]
fn distinguishes_cour_gaps_specials_and_unconfirmed_files() {
    let mut st = json!({"shows":{"a":{"kind":"anime","season":2,"total":12,"feeds":[{"offset":-12}]}},
        "status":{"a":{"at":100,"have":[1,2,3,4,5,6,8],"aired":[13,14,15,16,17,18,19,20],"gaps":[7],
        "decisions":[{"n":8,"accepted":true,"at":70},{"title":"SP","reason":"待确认集数或特别篇"},{"n":7,"reason":"分辨率不足"}]}}});
    let d = detail(&st, "a");
    let rows = &d["episodes"];
    assert_eq!(rows[5]["status"], "待确认");
    assert_eq!(rows[6]["reason"], "分辨率不足");
    assert_eq!(rows[8]["status"], "未播");
    assert_eq!(d["discoveryDelay"], 30);
    assert_eq!(d["specials"], json!(["SP"]));
    st["jobs"]["t"] = json!({"tag":"t","key":"a","kind":"anime","n":7,"state":"完成","progress":1});
    assert_eq!(detail(&st, "a")["episodes"][6]["status"], "已交付");
}

#[test]
fn anime_inherits_kind_and_requires_a_unique_matching_copy_for_old_receipts() {
    let mut st = json!({"shows":{"a":{"kind":"anime","season":2,"total":1}},
        "history":{"a":{"1":{"identity":[2,3,4],"path":"item","url":"fixture"}}},
        "jobs":{"t":{"key":"a","tag":"t","state":"完成","n":1,"url":"fixture","path":"item","_copies":[["src",[],"item",[1,2,3,4]]]}}});
    let check = |st: &serde_json::Value| crate::snapshot::receipt(st, "t", &st["jobs"]["t"]);
    assert_eq!(check(&st), Some([1, 2, 3, 4]));
    assert_eq!(detail(&st, "a")["episodes"][0]["tag"], "t");
    st["jobs"]["t"]["_copies"][0][3][2] = json!(9);
    assert_eq!(check(&st), None);
    st["history"]["a"]["1"]["device"] = json!(1);
    assert_eq!(check(&st), Some([1, 2, 3, 4]));
}

#[test]
fn distinguishes_outages_air_dates_and_manual_backfill_eligibility() {
    let mut st = json!({"live":true,"interval":15,"shows":{"k":{"kind":"movie","releaseDate":"2999-12-01","enabled":true}}});
    let status = |st: &serde_json::Value| detail(st, "k")["episodes"][0]["status"].clone();
    assert_eq!(status(&st), "待发行");
    st["shows"]["k"]["releaseDate"] = json!("2000-01-01");
    assert_eq!(status(&st), "待确认");
    st["status"]["k"] = json!({"at":100});
    assert_eq!(status(&st), "等待合格资源");
    assert_eq!(detail(&st, "k")["retryAt"], 1000);
    for (error, expected) in [
        ("下载器未连接", "下载器不可用"),
        ("迅雷离线", "下载器不可用"),
        ("磁盘空间不足", "存储不可用"),
        ("找不到目录", "存储不可用"),
        ("挂载丢失", "存储不可用"),
        ("请求超时", "来源暂不可用"),
    ] {
        st["status"]["k"]["errors"] = json!([error]);
        assert_eq!(status(&st), expected);
    }
    st["shows"]["k"] = json!({"kind":"series","total":2,"enabled":false});
    st["status"]["k"] = json!({});
    assert_eq!(status(&st), "已暂停");
    st["shows"]["k"]["enabled"] = json!(true);
    assert_eq!(status(&st), "待确认");
    st["shows"]["k"]["skip"] = json!([1]);
    st["status"]["k"] = json!({"gaps":[2],"retryAt":300});
    assert_eq!(status(&st), "已忽略");
    assert_eq!(detail(&st, "k")["canBackfill"], true);
    assert_eq!(detail(&st, "k")["retryAt"], 300);
    st["status"]["k"]["backfillPending"] = json!(true);
    assert_eq!(detail(&st, "k")["canBackfill"], false);
    st["live"] = json!(false);
    assert!(detail(&st, "k")["retryAt"].is_null());
}

#[test]
fn projects_active_pack_and_newer_episode_states_without_promoting_downloads() {
    let mut st = json!({"live":true,"shows":{"k":{"kind":"series","enabled":true,"total":3}},
        "status":{"k":{"gaps":[2],"at":1}},
        "jobs":{"p":{"kind":"series","key":"k","n":1,"tag":"p","at":2,"state":"downloading","_pack":{},"_episodes":[1,2,3]},
                "x":{"kind":"series","key":"k","n":0,"tag":"x","state":"完成"},
                "y":{"kind":"series","key":"k","n":5001,"tag":"y","state":"完成"},
                "z":{"kind":"series","key":"k","n":2,"tag":"other","state":"完成"},
                "t":{"kind":"series","key":"k","n":2,"tag":"t","at":3,"state":"提交中","progress":1}}});
    for (state, expected) in [
        ("异常", "需处理"),
        ("checkingUP", "校验中"),
        ("stalledUP", "等待入库"),
        ("stoppedDL", "已暂停"),
        ("等待迅雷确认", "下载中"),
        ("下载中", "下载中"),
    ] {
        st["jobs"]["t"]["state"] = json!(state);
        let result = detail(&st, "k");
        let list = result["episodes"].as_array().unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0]["status"], "下载中");
        assert_eq!(list[1]["status"], expected);
        assert_eq!(list[2]["tag"], "p");
        assert_eq!(result["canBackfill"], false);
        assert_eq!(result["acquired"], 0);
    }
}

#[test]
fn limits_backfill_and_job_ownership_across_mixed_seasons() {
    let mut st = json!({"live":true,"shows":{"a":{"kind":"anime","enabled":true,"total":3}},
     "status":{"a":{"at":10,"aired":[1,2],"errors":["请求超时"],"gaps":[1],
         "decisions":[{"accepted":true,"at":0},{"accepted":true,"at":11}]}},
     "jobs":{"a":{"kind":"anime","key":"a","n":3,"tag":"a","at":3,"state":"完成","_pack":{}},
             "b":{"kind":"anime","key":"a","n":3,"tag":"b","at":1,"state":"完成"},
             "c":{"kind":"series","key":"a","n":1,"tag":"c","state":"完成"},
             "d":{"kind":"anime","key":"another","n":2,"tag":"d","state":"完成"}}});
    let d = detail(&st, "a");
    assert_eq!(d["canBackfill"], false);
    assert_eq!(d["episodes"][0]["status"], "来源暂不可用");
    assert_eq!(d["episodes"][1]["status"], "等待合格资源");
    assert_eq!(d["episodes"][2]["tag"], "a");
    assert!(d["discoveryDelay"].is_null());
    st["status"]["a"]["aired"] = json!([]);
    assert_eq!(detail(&st, "a")["episodes"][1]["status"], "来源暂不可用");
    st["shows"]["a"]["kind"] = json!("series");
    assert_eq!(detail(&st, "a")["episodes"][0]["tag"], "c");
    st["shows"]["a"]["enabled"] = json!(false);
    assert_eq!(detail(&st, "a")["canBackfill"], false);
}

#[test]
fn rejects_ambiguous_legacy_manifests_and_mismatched_owners() {
    let mut st = json!({"shows":{"a":{"kind":"anime"}},"history":{"a":{"1":{"identity":[2,3,4],"path":"item","url":"fixture"}}}});
    let job = json!({"key":"a","tag":"t","kind":"anime","state":"完成","n":1,"url":"fixture","path":"item",
        "_copies":[["src",[],"other",[1,2,3,4]],["src",[],"item",[]],["src",[],"item",[1,2,3,4]],["src",[],"item",[5,2,3,4]]]});
    assert_eq!(crate::snapshot::receipt(&st, "t", &job), None);
    let mut wrong = job.clone();
    wrong["kind"] = json!("movie");
    assert_eq!(crate::snapshot::receipt(&st, "t", &wrong), None);
    st["shows"]["a"]["kind"] = json!("series");
    assert_eq!(crate::snapshot::receipt(&st, "t", &job), None);
    st["shows"]["a"]["kind"] = json!("unknown");
    assert_eq!(crate::snapshot::receipt(&st, "t", &job), None);
}
