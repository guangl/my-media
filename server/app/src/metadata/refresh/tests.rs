use super::{merge, refresh_days};
use chrono::NaiveDate;
use serde_json::json;

#[test]
fn refresh_schedule_and_locks() {
    let today = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    let mut f = json!({"title":"自定","summary":"简介","status":"Ended","ended":"2026-11-14"});
    assert_eq!(refresh_days(&f, 0, today), 30);
    f["ended"] = json!("2026-11-15");
    assert_eq!(refresh_days(&f, 0, today), 7);
    f["status"] = json!("Returning Series");
    assert_eq!(refresh_days(&f, 0, today), 1);
    assert_eq!(refresh_days(&json!({}), 0, today), 1);
    assert_eq!(refresh_days(&f, 11, today), 11);
    merge(
        &mut f,
        &json!({"summary":"","title":"新值","rating":8.9}),
        &["title".into()],
        true,
    );
    assert_eq!(f["title"], "自定");
    assert_eq!(f["summary"], "简介");
    assert_eq!(f["rating"], "8.9");
}
