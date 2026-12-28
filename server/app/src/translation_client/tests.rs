use super::{Endpoint, Failure, Reply, Request};
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode, Uri},
    routing::post,
};
use reqwest::{Client, Method, header::AUTHORIZATION};
use serde_json::{Value, json};
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::net::TcpListener;

impl Endpoint {
    pub(crate) fn test_loopback(address: SocketAddr) -> Self {
        assert!(address.ip().is_loopback());
        Self::from_base(&format!("http://{address}"), "test".into()).unwrap()
    }
}

#[test]
fn splits_only_explicit_gateway_and_model_output_failures() {
    let mut bare = Failure::http(502, b"");
    assert!(bare.can_split_batch());
    bare.retryable = false;
    assert!(!bare.can_split_batch());
    for code in [
        "output_count",
        "output_markup",
        "output_invalid_json",
        "output_invalid_text",
    ] {
        let body = json!({"error":{"code":code,"retryable":true}}).to_string();
        assert!(Failure::http(502, body.as_bytes()).can_split_batch());
        for status in [403, 429, 503, 504] {
            assert!(!Failure::http(status, body.as_bytes()).can_split_batch());
        }
    }
    for error in [
        json!({"error":{"code":"output_count","retryable":false}}),
        json!({"error":{"code":"output_count"},"retryable":false}),
        json!({"error":{"code":"provider_content_filtered"}}),
        json!({"error":{"code":"provider_quota"}}),
        json!({"error":{"code":"provider_auth"}}),
        json!({"error":{"code":"provider_rate_limit"}}),
        json!({"error":{"code":"provider_timeout"}}),
        json!({"error":{"code":"provider_read"}}),
        json!({"error":{"code":"provider_unavailable"}}),
        json!({"error":{"code":"unknown"}}),
    ] {
        assert!(!Failure::http(502, error.to_string().as_bytes()).can_split_batch());
    }
    for code in ["interrupted", "timeout", "connect", "invalid_json", "stale"] {
        assert!(!Failure::local(code, "test").can_split_batch());
    }
    let request = Request {
        texts: vec!["a".into(), "b".into()],
        subtitle: true,
        ..Request::default()
    };
    let count = Reply::<String>::decode(br#"{"translations":["a"]}"#, &request).unwrap_err();
    assert!(count.can_split_batch());
    for body in [
        r#"{"translations":[],"retryable":false}"#,
        r#"{"translations":[],"error":{"retryable":false}}"#,
        r#"{"translations":[],"error":{"code":"provider_content_filtered"}}"#,
        r#"{"translations":["a","b"],"error":{"retryable":false}}"#,
        r#"{"translations":["a""#,
    ] {
        let error = Reply::<String>::decode(body.as_bytes(), &request).unwrap_err();
        assert!(!error.can_split_batch());
    }
}

#[test]
fn metadata_override_is_all_or_nothing() {
    let shared = || Endpoint::from_base("http://translation:8788", "shared".into());
    let fallback = Endpoint::metadata_override(None, None, shared).unwrap();
    assert_eq!(fallback.url.as_str(), "http://translation:8788/translate");
    assert_eq!(fallback.token, "shared");

    let url = "https://example.org/custom?version=1";
    let endpoint =
        Endpoint::metadata_override(Some(url.into()), Some("legacy".into()), shared).unwrap();
    assert_eq!(endpoint.url.as_str(), url);
    assert_eq!(endpoint.token, "legacy");
    assert!(Endpoint::metadata_override(Some(url.into()), None, shared).is_err());
    assert!(Endpoint::metadata_override(None, Some("legacy".into()), shared).is_err());
    assert!(
        Endpoint::metadata_override(Some("bad".into()), Some("legacy".into()), shared).is_err()
    );
}

#[test]
fn rejects_invalid_addresses_and_tokens() {
    for url in [
        "bad",
        "file:///tmp",
        "ftp://example.org",
        "https://user:password@example.org",
        "https://example.org/#fragment",
        "https://example.org/?query",
    ] {
        assert!(Endpoint::from_base(url, "token".into()).is_err(), "{url}");
    }
    for token in ["", "invalid space", "invalid\r\nheader", "非 ASCII"] {
        assert!(Endpoint::from_base("https://example.org", token.into()).is_err());
    }
}

#[test]
fn standby_requires_a_complete_distinct_endpoint_and_partitions_caches() {
    let primary = || Endpoint::from_base("https://example.org", "one".into()).unwrap();
    for (base, token) in [
        (None, Some("two")),
        (Some("https://two.test"), None),
        (Some("https://two.test"), Some("bad token")),
        (Some("https://example.org//"), Some("two")),
        (Some("https://two.test/?x"), Some("two")),
    ] {
        let endpoint = primary().configure_standby(base.map(String::from), token.map(String::from));
        assert!(endpoint.standby.is_none());
        assert_eq!(endpoint.cache_identity(), primary().cache_identity());
    }
    let alternate = |token: &str| {
        primary().configure_standby(Some("https://two.test/alt".into()), Some(token.into()))
    };
    assert_ne!(
        alternate("two").cache_identity(),
        primary().cache_identity()
    );
    assert_ne!(
        alternate("two").cache_identity(),
        alternate("rotated").cache_identity()
    );
    let explicit = Endpoint::metadata_override(
        Some("https://metadata.test/translate".into()),
        Some("dedicated".into()),
        || Ok(alternate("two")),
    )
    .unwrap();
    assert!(explicit.standby.is_none());
    for code in ["timeout", "interrupted", "invalid_json"] {
        assert!(!Failure::local(code, "test").can_switch());
    }
    assert!(Failure::local("connect", "test").can_switch());
}

#[tokio::test]
async fn standby_obeys_vetoes_rechecks_the_lease_and_switches_back() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let endpoint = Endpoint::from_base(&base, "primary".into())
        .unwrap()
        .configure_standby(Some(format!("{base}/backup")), Some("secondary".into()));
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&calls);
    let handler = post(
        move |uri: Uri, headers: HeaderMap, Json(body): Json<Value>| {
            let seen = Arc::clone(&seen);
            async move {
                let backup = uri.path() == "/backup/translate";
                let token = if backup {
                    "Bearer secondary"
                } else {
                    "Bearer primary"
                };
                assert_eq!(headers[AUTHORIZATION], token);
                let text = body["texts"][0].as_str().unwrap();
                seen.lock().unwrap().push((text.to_owned(), backup));
                let (status, response) = match text {
                    "auth" => (401, json!({})),
                    "timeout" => (504, json!({})),
                    "veto" => (429, json!({"error":{"retryable":false}})),
                    "quota" => (502, json!({"error":{"code":"provider_quota"}})),
                    "count" => (200, json!({"translations":[]})),
                    "stale" | "both" => (503, json!({})),
                    "mixed" if !backup => (429, json!({})),
                    "mixed" | "split" => (
                        502,
                        json!({"error":{"code":"output_count","retryable":true}}),
                    ),
                    "outage" if !backup => (503, json!({})),
                    "return" if backup => (429, json!({})),
                    _ => (200, json!({"translations":["成功"]})),
                };
                (StatusCode::from_u16(status).unwrap(), Json(response))
            }
        },
    );
    let app = Router::new()
        .route("/translate", handler.clone())
        .route("/backup/translate", handler);
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = Client::builder().no_proxy().build().unwrap();
    let request = |text: &str| Request {
        target_language: "zh-CN".into(),
        texts: vec![text.into()],
        ..Request::default()
    };
    let verify = |text: &str, order: &[bool]| {
        let expected: Vec<_> = order
            .iter()
            .map(|&backup| (text.to_owned(), backup))
            .collect();
        assert_eq!(std::mem::take(&mut *calls.lock().unwrap()), expected);
    };
    for text in ["auth", "timeout", "veto", "quota", "count"] {
        assert!(
            endpoint
                .send::<String>(&client, &request(text))
                .await
                .is_err()
        );
        verify(text, &[false]);
    }
    let stale = endpoint
        .send_checked::<String>(&client, &request("stale"), async || Err("stopped"))
        .await
        .unwrap_err();
    assert_eq!(stale.message, "stopped");
    verify("stale", &[false]);
    assert!(
        endpoint
            .send::<String>(&client, &request("both"))
            .await
            .unwrap_err()
            .retryable
    );
    verify("both", &[false, true]);
    for (text, can_split) in [("mixed", false), ("split", true)] {
        let failure = endpoint
            .send::<String>(&client, &request(text))
            .await
            .unwrap_err();
        assert_eq!(failure.can_split_batch(), can_split);
        verify(text, &[false, true]);
    }
    for (text, order) in [
        ("outage", &[false, true][..]),
        ("next", &[true]),
        ("return", &[true, false]),
        ("normal", &[false]),
    ] {
        let result = endpoint
            .send::<String>(&client, &request(text))
            .await
            .unwrap();
        assert_eq!(result.translations, ["成功"]);
        verify(text, order);
    }
    task.abort();
}

#[test]
fn limits_retries_to_transient_errors_and_honors_vetoes() {
    for (code, status, retryable, hint) in [
        ("unauthorized", 401, false, "令牌"),
        ("not_found", 404, false, "/translate"),
        ("method_not_allowed", 405, false, "POST"),
        ("unsupported_media_type", 415, false, "Content-Type"),
        ("body_too_large", 413, false, "100,000"),
        ("invalid_json", 400, false, "截断"),
        ("invalid_request", 422, false, "字段"),
        ("invalid_language", 400, false, "语言代码"),
        ("invalid_count", 400, false, "24"),
        ("invalid_text", 400, false, "空字符"),
        ("text_too_long", 400, false, "4000"),
        ("batch_too_large", 400, false, "每批"),
        ("invalid_fields", 400, false, "64"),
        ("invalid_context", 400, false, "前文"),
        ("provider_auth", 502, false, "API_KEY"),
        ("provider_quota", 502, false, "额度"),
        ("provider_model", 502, false, "MODEL"),
        ("provider_timeout", 504, false, "超时"),
        ("provider_read", 502, false, "用量"),
        ("provider_invalid_json", 502, false, "格式"),
        ("provider_truncated", 502, false, "截断"),
        ("provider_empty", 502, false, "配置"),
        ("provider_rejected", 502, false, "参数"),
        ("provider_content_filtered", 502, false, "内容"),
        ("provider_too_large", 502, false, "过大"),
        ("provider_rate_limit", 502, true, "限流"),
        ("provider_unavailable", 502, true, "网络"),
        ("output_count", 502, true, "条目"),
        ("output_markup", 502, true, "标记"),
        ("output_invalid_json", 502, true, "JSON"),
        ("output_invalid_text", 502, true, "分行"),
        ("busy", 429, true, "并发"),
    ] {
        for flag in [true, false] {
            let payload = json!({"error":{
                "code":code, "retryable":flag, "stage":"proofread",
                "message":"private dialogue", "action":"private token", "index":2
            }});
            let failure = Failure::http(status, payload.to_string().as_bytes());
            assert_eq!(failure.retryable, retryable && flag, "{code}");
            assert!(failure.message.contains(hint), "{code}");
            let safe = json!(failure);
            assert_eq!(safe["stage"], "proofread");
            assert_eq!(safe["code"], code);
            assert_eq!(safe["index"], 2);
            assert!(!safe.to_string().contains("private"));
        }
    }
}

#[test]
fn falls_back_to_status_for_legacy_and_unrecognized_errors() {
    for status in [400, 401, 403, 404, 408, 413, 415, 429, 500, 502, 503, 504] {
        let failure = Failure::http(status, b"<html>private</html>");
        assert_eq!(failure.retryable, matches!(status, 429 | 502 | 503));
        assert!(failure.message.contains("请"));
        assert!(!failure.message.contains("private"));
    }
    assert!(Failure::http(503, &[]).message.contains("翻译服务请求失败"));
    let unknown = Failure::http(
        502,
        br#"{"error":{"code":"private","stage":"private","retryable":false}}"#,
    );
    assert!(!unknown.retryable);
    assert!(!format!("{unknown:?}").contains("private"));
}

#[tokio::test]
async fn handles_bounded_responses_and_preserves_missing_metadata() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = Endpoint::from_base(
        &format!("http://{}", listener.local_addr().unwrap()),
        "fixture".into(),
    )
    .unwrap();
    let app = Router::new().route(
        "/translate",
        post(|Json(body): Json<Value>| async move {
            match body["texts"][0].as_str() {
                Some("quota") => (
                    StatusCode::BAD_GATEWAY,
                    Json(json!({"error":{"code":"provider_quota","retryable":false}})),
                ),
                Some("large_error") => (
                    StatusCode::BAD_GATEWAY,
                    Json(json!({"error":{"message":"x".repeat(16 * 1024), "retryable":false}})),
                ),
                Some("large") => (
                    StatusCode::OK,
                    Json(json!({"translations":["x".repeat(160_000)]})),
                ),
                Some("count") => (StatusCode::OK, Json(json!({"translations":[]}))),
                _ => (StatusCode::OK, Json(json!({"translations":[null]}))),
            }
        }),
    );
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = Client::builder().no_proxy().build().unwrap();
    let request = |text: &str| Request {
        target_language: "zh".to_owned(),
        texts: vec![text.to_owned()],
        ..Request::default()
    };
    let metadata = endpoint
        .send::<Option<String>>(&client, &request("null"))
        .await
        .unwrap();
    assert_eq!(metadata.translations, vec![None]);
    for (text, code) in [
        ("null", "invalid_json"),
        ("count", "unexpected_translation_count"),
        ("large", "response_too_large"),
        ("large_error", "http"),
        ("quota", "provider_quota"),
    ] {
        let failure = endpoint
            .send::<String>(&client, &request(text))
            .await
            .unwrap_err();
        assert_eq!(json!(failure)["code"], code);
        assert!(!failure.retryable);
    }
    task.abort();
}

#[test]
fn sends_authenticated_requests_under_the_configured_prefix() {
    let endpoint = Endpoint::from_base("https://example.org/api//", "fixture".into()).unwrap();
    let client = Client::builder().no_proxy().build().unwrap();
    for (subtitle, seconds) in [(true, 85), (false, 35)] {
        let request = Request {
            target_language: "zh".into(),
            texts: vec!["Hello".into()],
            subtitle,
            ..Request::default()
        };
        let post = endpoint.post(&client, &request).build().unwrap();
        assert_eq!(post.method(), Method::POST);
        assert_eq!(post.url().as_str(), "https://example.org/api/translate");
        assert_eq!(post.headers()[AUTHORIZATION], "Bearer fixture");
        assert_eq!(post.timeout(), Some(&Duration::from_secs(seconds)));
        let payload: Value =
            serde_json::from_slice(post.body().unwrap().as_bytes().unwrap()).unwrap();
        assert_eq!(payload["texts"], json!(["Hello"]));
        assert_eq!(payload["target_language"], "zh");
        assert_eq!(payload["subtitle"].as_bool().unwrap_or_default(), subtitle);
        assert!(!payload.to_string().contains("fixture"));
    }
}

#[test]
fn preserves_metadata_and_subtitle_wire_formats() {
    for value in [
        json!({"target_language":"zh-CN", "texts":["Home"], "fields":["title"]}),
        json!({"target_language":"zh", "texts":["Yes"], "subtitle":true,
            "context":{"previous":[["Ready?", "准备好了吗？"]],"next":["Go!"]}}),
    ] {
        let request: Request = serde_json::from_value(value.clone()).unwrap();
        let reply = Reply::<String>::decode(
            br#"{"translations":["translated"],"proofread":true}"#,
            &request,
        )
        .unwrap();
        assert!(reply.proofread);
        assert_eq!(reply.translations, ["translated"]);
        assert_eq!(serde_json::to_value(request).unwrap(), value);
    }
    let legacy: Reply<Option<String>> =
        serde_json::from_value(json!({"translations":[null, "家"]})).unwrap();
    assert_eq!(legacy.translations, [None, Some("家".into())]);
    assert!(!legacy.proofread);
    assert!(serde_json::from_value::<Reply>(json!({"translations":[null]})).is_err());
}
