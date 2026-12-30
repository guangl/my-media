use super::{INVALID, decode_reply, discover, feeds, labels};
use crate::support::{reply, with_env, with_http};
use axum::http::Response;
use serde_json::{Value, json};
use std::{fs::File, time::Duration};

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
