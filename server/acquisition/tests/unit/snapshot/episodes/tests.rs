use super::detail;
use serde_json::json;

#[test]
fn distinguishes_cour_gaps_specials_and_unconfirmed_files() {
    let mut st = json!({"shows":{"a":{"kind":"anime","season":2,"total":12,"feeds":[{"offset":-12}]}},
        "status":{"a":{"at":100,"have":[1,2,3,4,5,6,8],"aired":[13,14,15,16,17,18,19,20],"gaps":[7],
        "decisions":[{"title":"SP","reason":"待确认集数或特别篇"},{"n":7,"reason":"分辨率不足"}]}}});
    let d = detail(&st, "a");
    let rows = &d["episodes"];
    assert_eq!(rows[5]["status"], "待确认");
    assert_eq!(rows[6]["reason"], "分辨率不足");
    assert_eq!(rows[8]["status"], "未播");
    assert_eq!(d["specials"], json!(["SP"]));
    st["jobs"]["t"] = json!({"tag":"t","key":"a","kind":"anime","n":7,"state":"完成","progress":1});
    assert_eq!(detail(&st, "a")["episodes"][6]["status"], "已交付");
}
