use super::{MATCH, METHOD, compare, decode, resolve};
use crate::infrastructure::rpc::mymedia::inspector::v1::{
    InspectRequest, InspectResponse, MatchSamplesRequest, MatchSamplesResponse,
};
use axum::{
    Router,
    body::Bytes,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use buffa::Message;
use media_probe_core::report::Options;
use media_probe_core::samples::Region;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tokio::net::TcpListener;

#[tokio::test]
async fn gets_one_complete_protobuf_report_under_configured_prefix() {
    let data = json!({"format":{"format_name":"mp4","duration":"7"},
        "streams":[{"codec_name":"hevc","codec_type":"video","color_transfer":"smpte2084"},
        {"codec_name":"aac","codec_type":"audio"}]});
    let options = Options {
        file_bytes: 4294967297,
        hdr10_plus: true,
        invalid_subtitles: true,
        ..Default::default()
    };
    let local = resolve("", &data, &[], options).await.unwrap();
    let expected = InspectResponse {
        details_json: local.details.to_string(),
        summary: local.summary.clone(),
        audio: local.audio.clone(),
        video: local.video.clone(),
        duration: local.duration,
        dynamic: local.dynamic.clone(),
        ..Default::default()
    };
    let requests = Arc::new(AtomicUsize::new(0));
    let count = requests.clone();
    let data_text = data.to_string();
    let app = Router::new()
        .fallback(|| async { StatusCode::SERVICE_UNAVAILABLE })
        .route(
            &format!("/prefix{METHOD}"),
            post(move |headers: HeaderMap, body: Bytes| async move {
                count.fetch_add(1, Ordering::SeqCst);
                assert_eq!(headers["content-type"], "application/proto");
                assert_eq!(headers["connect-protocol-version"], "1");
                let input = InspectRequest::decode_from_slice(&body).unwrap();
                assert!(input.invalid_subtitles && input.hdr10_plus);
                assert_eq!(input.file_bytes, 4294967297);
                assert!(input.stderr.is_empty());
                assert_eq!(input.ffprobe_json, data_text);
                (
                    [("content-type", "application/proto")],
                    expected.encode_to_vec(),
                )
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/prefix/", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let remote = resolve(&base, &data, &[], options).await.unwrap();
    assert_eq!(remote.details, local.details);
    assert_eq!(remote.summary, local.summary);
    assert_eq!(remote.dynamic, "HDR10+");
    let fallback = resolve(&format!("{base}offline"), &data, &[], options)
        .await
        .unwrap();
    assert_eq!(fallback.details, local.details);
    assert_eq!(fallback.summary, local.summary);
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    task.abort();
}

#[test]
fn rejects_incomplete_or_mismatched_successful_inspections() {
    let options = Options {
        file_bytes: 10,
        ..Default::default()
    };
    let mut response = InspectResponse {
        details_json: "{}".to_owned(),
        ..Default::default()
    };
    assert!(decode(response.clone(), options).is_err());
    response.summary = "sample".into();
    response.duration = 12.;
    response.details_json = json!({"fileBytes":11}).to_string();
    assert!(decode(response.clone(), options).is_err());
    response.issue = "缺少音频轨".into();
    assert_eq!(decode(response, options).unwrap().issue, "缺少音频轨");
}

#[tokio::test]
async fn sends_one_batch_of_fingerprints_and_rejects_partial_results() {
    let source = vec![
        Region {
            audio: (1..21).collect(),
            video: vec![u64::MAX]
        };
        3
    ];
    let candidates = vec![source.clone(), vec![]];
    let local = compare("", &source, &candidates).await.unwrap();
    assert_eq!(local, [true, false]);
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let app = Router::new()
        .fallback(|| async { StatusCode::SERVICE_UNAVAILABLE })
        .route(
            MATCH,
            post(move |body: Bytes| async move {
                let input = MatchSamplesRequest::decode_from_slice(&body).unwrap();
                assert_eq!(input.source.len(), 3);
                assert_eq!(input.candidates.len(), 2);
                assert_eq!(input.candidates[0].regions[0].video, [u64::MAX]);
                let output = MatchSamplesResponse {
                    matches: if count.fetch_add(1, Ordering::SeqCst) == 0 {
                        vec![true, false]
                    } else {
                        vec![true]
                    },
                    ..Default::default()
                };
                (
                    [("content-type", "application/proto")],
                    output.encode_to_vec(),
                )
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    assert_eq!(compare(&base, &source, &candidates).await.unwrap(), local);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(compare(&base, &source, &candidates).await.is_err());
    assert_eq!(
        compare(&format!("{base}/offline"), &source, &candidates)
            .await
            .unwrap(),
        local
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    task.abort();
}
