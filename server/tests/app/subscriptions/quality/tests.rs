use super::{BUSY, Coordinator, UNAVAILABLE, defer, parallelism, request};
use crate::infrastructure::db::Database;
use mymedia_acquisition::Acquisition;
use serde_json::json;
use std::path::Path;
use std::{env, fs};
use tempfile::tempdir;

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

#[tokio::test]
#[ignore = "requires a disposable mymedia_test database"]
async fn monthly_plan_records_a_missing_catalog_item_and_defers_it() {
    let url = env::var("MYMEDIA_TEST_DATABASE_URL").unwrap();
    assert!(url.rsplit('/').next().unwrap().starts_with("mymedia_test"));
    let database = Database::new(Some(url));
    let pool = database.configured().unwrap();
    let dir = tempdir().unwrap();
    let path = dir.path().join("state.json");
    fs::write(&path, json!({"shows":{},"live":true}).to_string()).unwrap();
    let (owner, _wake) = Acquisition::hosted(path.clone(), |_| Ok(false)).unwrap();
    let runner = Coordinator {
        owner,
        monthly: true,
    };
    let _ = runner.step(&database, pool).await;
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert!(saved["_quality"]["month"].is_string(), "{saved}");
    let item = "00000000-0000-0000-0000-000000000042";
    runner
        .post(json!({"op":"plan","month":"2000-01","ids":[item]}))
        .await
        .unwrap();
    let runner = Coordinator {
        monthly: false,
        ..runner
    };
    assert_eq!(runner.step(&database, pool).await, None);
    assert_eq!(runner.review_one(pool, item.to_owned()).await, item);
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["_quality"]["bindRetries"][item], 1);
    assert!(saved["_quality"]["retry"][item].as_i64().unwrap() > 0);
}

#[test]
fn bounds_concurrent_quality_reads_independently_of_transfer_slots() {
    assert_eq!(parallelism(None), 4);
    assert_eq!(parallelism(Some("invalid")), 4);
    assert_eq!(parallelism(Some("0")), 1);
    assert_eq!(parallelism(Some("6")), 6);
    assert_eq!(parallelism(Some("100")), 8);
}
