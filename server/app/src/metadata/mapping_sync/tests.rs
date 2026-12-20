use super::ratings;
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
#[test]
fn filters_ratings_before_storage() {
    let ids = ["tt1".to_owned()].into_iter().collect();
    let data = b"tconst\taverageRating\tnumVotes\ntt1\t7.3\t40\ntt2\t8.1\t120\n";
    assert_eq!(
        ratings::parse(&data[..], &ids).unwrap(),
        vec![json!({"id":"tt1","score":"7.3","votes":"40"})]
    );
    assert!(ratings::parse(&b"broken"[..], &ids).is_err());
}
