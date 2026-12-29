use super::{METHOD, render};
use crate::infrastructure::rpc::mymedia::subtitles::v1::{RenderRequest, RenderResponse};
use axum::{
    Router,
    body::Bytes,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use buffa::Message;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use subtitle_core::{Cue, render_text};
use tokio::net::TcpListener;

#[tokio::test]
async fn sends_one_timeline_per_render_and_keeps_private_dialogue_local() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/prefix", listener.local_addr().unwrap());
    let cues = [Cue {
        start: 1000,
        end: 2000,
        text: "Hello".into(),
    }];
    let expected = render_text(&cues, 4., -500).unwrap();
    let attempts = Arc::new(AtomicUsize::new(0));
    let count = attempts.clone();
    let reply = expected.clone();
    let handler = post(move |headers: HeaderMap, bytes: Bytes| async move {
        assert_eq!(headers["content-type"], "application/proto");
        assert_eq!(headers["connect-protocol-version"], "1");
        let input = RenderRequest::decode_from_slice(&bytes).unwrap();
        assert_eq!(input.duration, 4.);
        assert_eq!(input.offset_ms, -500);
        assert!(input.srt.is_empty());
        assert_eq!(input.cues.len(), 1);
        assert_eq!(input.cues[0].start_ms, 1000);
        assert_eq!(input.cues[0].end_ms, 2000);
        assert_eq!(input.cues[0].text, "Hello");
        let srt = if count.fetch_add(1, Ordering::Relaxed) == 0 {
            reply
        } else {
            reply.replace("Hello", "altered")
        };
        let bytes = RenderResponse {
            srt,
            count: 1,
            ..Default::default()
        }
        .encode_to_vec();
        ([("content-type", "application/proto")], bytes)
    });
    let app = Router::new()
        .fallback(|| async { StatusCode::SERVICE_UNAVAILABLE })
        .route(&format!("/prefix{METHOD}"), handler);
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    assert_eq!(
        render(None, false, &cues, 4., -500).await.unwrap(),
        expected
    );
    assert_eq!(
        render(Some(&base), true, &cues, 4., -500).await.unwrap(),
        expected
    );
    assert_eq!(attempts.load(Ordering::Relaxed), 0);
    assert_eq!(
        render(Some(&base), false, &cues, 4., -500).await.unwrap(),
        expected
    );
    assert_eq!(attempts.load(Ordering::Relaxed), 1);
    assert!(render(Some(&base), false, &cues, 4., -500).await.is_err());
    assert_eq!(
        render(Some(&format!("{base}/offline")), false, &cues, 4., -500)
            .await
            .unwrap(),
        expected
    );
    assert_eq!(attempts.load(Ordering::Relaxed), 2);
    server.abort();
}
