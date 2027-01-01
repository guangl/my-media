use super::{
    INVALID, ManifestCache, decode_reply, discover, feed_report, feeds, labels, quality_episode,
};
use crate::support::{reply, with_env, with_http};
use axum::http::Response;
use serde_json::{Value, json};
use std::sync::Arc;
use std::{
    fs::File,
    time::{Duration, Instant},
};

const CONFIG: &[(&str, &str)] = &[
    ("MYMEDIA_DISCOVERY_URL", "http://127.0.0.1:8879"),
    ("MYMEDIA_DISCOVERY_TOKEN", "fixture"),
];

#[test]
fn checks_rpc_status_limits_and_label_response_shape() {
    let unavailable = ["订阅查询服务不可用", "订阅查询服务不可用"];
    with_env(CONFIG, || {
        assert_eq!(labels(), unavailable);
        let (rows, errors) = feeds(None, &json!({}));
        assert!(rows.is_empty());
        assert_eq!(errors, ["订阅查询服务不可用"]);
        let report = feed_report(None, &json!({}));
        assert!(report.items.is_empty() && report.warnings.is_empty());
        assert_eq!(report.errors, ["订阅查询服务不可用"]);
        with_http(
            |_| {
                Ok(Response::builder()
                    .status(400)
                    .body(r#"{"message":"Torrents.csv HTTP 500"}"#)
                    .unwrap()
                    .into())
            },
            || {
                assert_eq!(
                    super::search("", &mut json!({})),
                    Err("Torrents.csv HTTP 500")
                )
            },
        );
        for (status, body) in [
            (302, r#"{"resultJson":"[\"a\",\"b\"]"}"#),
            (200, "bad"),
            (200, r#"{"resultJson":"bad"}"#),
            (200, r#"{"resultJson":"[]"}"#),
        ] {
            with_http(
                move |_| {
                    Ok(Response::builder()
                        .status(status)
                        .body(body)
                        .unwrap()
                        .into())
                },
                || assert_eq!(labels(), unavailable),
            );
        }
        with_http(
            |req| {
                assert_eq!(
                    req.url().path(),
                    "/mymedia.subscriptions.v1.SubscriptionsService/Execute"
                );
                assert_eq!(req.headers()["authorization"], "Bearer fixture");
                assert_eq!(req.timeout(), Some(&Duration::from_millis(500)));
                reply(json!({"resultJson":json!(["one","two"]).to_string()}))
            },
            || assert_eq!(labels(), ["one", "two"]),
        );
    });
    assert_eq!(decode_reply(&mut File::open(".").unwrap()), Err(INVALID));
    assert_eq!(decode_reply(&mut std::io::repeat(0)), Err(INVALID));
}

#[test]
fn keyword_search_omits_calendar_and_rejects_malformed_lists() {
    with_env(CONFIG, || {
        with_http(
            |req| {
                assert_eq!(req.timeout(), Some(&Duration::from_secs(120)));
                let request: Value =
                    serde_json::from_slice(req.body().unwrap().as_bytes().unwrap()).unwrap();
                let args: Value =
                    serde_json::from_str(request["parametersJson"].as_str().unwrap()).unwrap();
                assert_eq!(args["query"]["Calendar"][1], json!([]));
                reply(json!({"resultJson":"{}"}))
            },
            || {
                assert_eq!(
                    discover(&json!({"kind":"anime","q":"Ocean"}), &|| panic!(
                        "unexpected calendar"
                    )),
                    Err(INVALID)
                )
            },
        );
    });
}

#[test]
fn blank_anime_search_supplies_the_calendar_only_for_anime() {
    with_env(CONFIG, || {
        with_http(
            |req| {
                let body: Value =
                    serde_json::from_slice(req.body().unwrap().as_bytes().unwrap()).unwrap();
                let args: Value =
                    serde_json::from_str(body["parametersJson"].as_str().unwrap()).unwrap();
                let calendar = &args["query"]["Calendar"];
                if calendar[0]["kind"] == "anime" {
                    assert_eq!(calendar[1], json!([{"id":7}]));
                } else {
                    assert_eq!(calendar[1], json!([]));
                }
                reply(json!({"resultJson":"[]"}))
            },
            || {
                assert_eq!(
                    discover(&json!({"kind":"anime","q":" "}), &|| vec![json!({"id":7})]).unwrap(),
                    json!([])
                );
                assert_eq!(
                    discover(&json!({"kind":"movie"}), &|| panic!(
                        "movie requested calendar"
                    ))
                    .unwrap(),
                    json!([])
                );
            },
        )
    })
}

#[test]
fn host_reuses_verified_manifests() {
    let cache = ManifestCache::default();
    assert!(cache.read("a", &|| Err("来源请求超时")).is_err());
    let data = cache.read("a", &|| Ok(Arc::from([1]))).unwrap();
    assert!(Arc::ptr_eq(&data, &cache.read("a", &|| panic!()).unwrap()));
    assert!(cache.read("b", &|| Err("来源 HTTP 404")).is_err());
    assert_eq!(cache.read("b", &|| panic!()), Err("来源 HTTP 404"));
}

#[test]
fn manifest_capacity_never_evicts_in_flight_requests() {
    let cache = ManifestCache::default();
    for n in 0..16 {
        cache.read(&n.to_string(), &|| Ok(Arc::from([1]))).unwrap();
    }
    let held = cache.0.lock().unwrap().clone();
    cache.read("busy", &|| Ok(Arc::from([2]))).unwrap();
    assert!(!cache.0.lock().unwrap().contains_key("busy"));
    drop(held);
    cache.read("new", &|| Ok(Arc::from([3]))).unwrap();
    assert_eq!(cache.0.lock().unwrap().len(), 16);
    with_env(CONFIG, || {
        with_http(
            |_| reply(json!({"resultJson": "\"Zm9v\""})),
            || {
                let pack = json!({"episodeRange":"1-3","ep":1,"url":"https://anibt.net/api/torrent/rel_pack.torrent"});
                assert_eq!(quality_episode(pack, 1, 2), Ok(None));
            },
        )
    });
}

#[test]
fn full_manifest_cache_reuses_hits_refreshes_stale_data_and_reclaims_expired_slots() {
    let cache = ManifestCache::default();
    for i in 0..16 {
        cache.read(&i.to_string(), &|| Ok(Arc::from([i]))).unwrap();
    }
    let expire = |key: &str| {
        cache.0.lock().unwrap()[key]
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .0 = Instant::now();
    };
    assert_eq!(&*cache.read("0", &|| panic!("cache miss")).unwrap(), &[0]);
    expire("0");
    assert_eq!(&*cache.read("0", &|| Ok(Arc::from([77]))).unwrap(), &[77]);
    expire("1");
    cache.read("new", &|| Ok(Arc::from([88]))).unwrap();
    let entries = cache.0.lock().unwrap();
    assert_eq!(entries.len(), 16);
    assert!(!entries.contains_key("1"));
    assert!(entries.contains_key("new"));
}
