use super::{revision, verify};
use serde_json::json;

#[test]
fn rejects_dirty_releases_path_injection_and_corrupt_assets() {
    let mut m = json!({"sourceCommit":"e".repeat(40),"schemaVersion":1,"sourceDirty":false,"counts":{"subjects":2,"episodes":4}});
    assert!(revision(&m).is_ok());
    m["sourceDirty"] = json!(true);
    assert!(revision(&m).is_err());
    m["sourceDirty"] = json!(false);
    m["sourceCommit"] = json!("../release");
    assert!(revision(&m).is_err());
    assert!(verify(vec![0], &json!("wrong")).is_err());
}
