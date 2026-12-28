use super::request;
use serde_json::json;
use std::path::Path;

#[test]
fn binds_only_catalogue_identity_and_discards_injected_sources() {
    let (body, path) = request(
        &json!({"op":"upgrade","choice":"a","url":"file:///tmp","_movie":{"relative":"forged"},"anime":"true"}),
        json!({"itemId":"movie","path":"/media/test.mkv","relative":"test.mkv","fingerprint":"trusted"}),
    );
    assert_eq!(path, Path::new("/media/test.mkv"));
    assert_eq!(body["_movie"]["relative"], "test.mkv");
    assert!(body.get("choice").is_none());
    assert!(body.get("anime").is_none());
    assert!(body.get("url").is_none());
    assert!(body["_movie"]["path"].is_null());
}
