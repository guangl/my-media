use super::{BUSY, UNAVAILABLE, defer, request};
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

#[test]
fn distinguishes_unavailable_catalogue_from_stale_file_and_playback() {
    assert_eq!(defer("m", BUSY)["busy"], true);
    assert_eq!(defer("m", UNAVAILABLE)["unavailable"], true);
    let stale = defer("m", "文件已变动");
    assert_eq!(stale["reason"], "文件已变动");
    assert_eq!(stale["busy"], false);
    assert_eq!(stale["unavailable"], false);
}
