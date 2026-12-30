use super::{
    FAILED, call_with, method_url,
    mymedia::subtitles::v1::{LookupRequest, LookupResponse},
};
use axum::{
    Router,
    body::Body,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use futures_util::stream;
use std::{io, time::Duration};
use tokio::net::{TcpListener, TcpSocket};

#[test]
fn preserves_reverse_proxy_prefix_and_rejects_embedded_credentials() {
    assert_eq!(
        method_url("https://host/subtitles/", "/Service/Lookup")
            .unwrap()
            .as_str(),
        "https://host/subtitles/Service/Lookup"
    );
    for url in [
        "file:///local",
        "https://u:pass@host",
        "https://host?token=key",
        "https://host#fragment",
        "invalid",
    ] {
        assert!(method_url(url, "/Service/Lookup").is_err());
    }
}

#[tokio::test]
async fn preserves_error_status_but_never_follows_redirects_or_echoes_credentials() {
    let router = Router::new()
        .route(
            "/denied",
            post(|headers: HeaderMap| async move {
                assert_eq!(headers["connect-protocol-version"], "1");
                assert_eq!(headers["content-type"], "application/proto");
                assert_eq!(headers["authorization"], "Bearer secret");
                (
                    StatusCode::UNAUTHORIZED,
                    [("content-type", "application/json")],
                    r#"{"message":"credential secret"}"#,
                )
            }),
        )
        .route(
            "/redirect",
            post(|| async { (StatusCode::TEMPORARY_REDIRECT, [("location", "/denied")]) }),
        )
        .route(
            "/wrong",
            post(|| async { ([("content-type", "application/json")], "{}") }),
        )
        .route(
            "/oversize",
            post(|| async {
                (
                    StatusCode::BAD_REQUEST,
                    [("content-type", "application/json")],
                    " ".repeat(17000),
                )
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    for (path, status) in [
        ("/denied", StatusCode::UNAUTHORIZED),
        ("/redirect", StatusCode::SERVICE_UNAVAILABLE),
        ("/wrong", StatusCode::SERVICE_UNAVAILABLE),
        ("/oversize", StatusCode::SERVICE_UNAVAILABLE),
    ] {
        let result = call_with::<_, LookupResponse>(
            &base,
            path,
            &LookupRequest::default(),
            "secret",
            Duration::from_secs(5),
        )
        .await;
        assert_eq!(result.unwrap_err(), (status, FAILED.into()));
    }
    task.abort();
}

#[tokio::test]
async fn distinguishes_network_outages_from_invalid_data_and_refusals() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new()
        .route(
            "/timeout",
            post(|| async {
                (
                    [("content-type", "application/proto")],
                    Body::from_stream(stream::pending::<Result<Vec<u8>, io::Error>>()),
                )
            }),
        )
        .route(
            "/malformed",
            post(|| async { ([("content-type", "application/proto")], vec![0xff_u8]) }),
        )
        .route(
            "/limited",
            post(|| async {
                (
                    StatusCode::TOO_MANY_REQUESTS,
                    [("content-type", "application/json")],
                    "{}",
                )
            }),
        )
        .route(
            "/interrupted",
            post(|| async {
                (
                    StatusCode::BAD_REQUEST,
                    [("content-type", "application/json")],
                    Body::from_stream(stream::pending::<Result<Vec<u8>, io::Error>>()),
                )
            }),
        )
        .route("/gateway", post(|| async { StatusCode::BAD_GATEWAY }))
        .route("/slow", post(|| async { StatusCode::GATEWAY_TIMEOUT }));
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let input = LookupRequest::default();
    for (method, token) in [("/malformed", "bad\nheader"), ("/interrupted", "")] {
        let err = call_with::<_, LookupResponse>(
            &base,
            method,
            &input,
            token,
            Duration::from_millis(400),
        )
        .await
        .unwrap_err();
        assert_eq!(err, (StatusCode::SERVICE_UNAVAILABLE, FAILED.into()));
    }
    for path in ["/timeout", "/gateway", "/slow"] {
        let reply =
            call_with::<_, LookupResponse>(&base, path, &input, "", Duration::from_millis(250))
                .await;
        assert!(matches!(reply, Ok(None)), "{path}: {reply:?}");
    }
    for path in ["/limited", "/malformed"] {
        assert!(
            super::compute::<_, LookupResponse>(&base, path, &input)
                .await
                .is_err()
        );
    }
    assert!(
        super::compute::<_, LookupResponse>("file:///x", "/test", &input)
            .await
            .is_err()
    );
    // A stopped listener can still have active keep-alive connections.
    // Reserve a separate port that has never accepted a connection.
    let offline = TcpSocket::new_v4().unwrap();
    offline.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let refused = format!("http://{}", offline.local_addr().unwrap());
    let reply = super::compute::<_, LookupResponse>(&refused, "/test", &input).await;
    assert!(matches!(reply, Ok(None)), "{reply:?}");
    task.abort();
}
