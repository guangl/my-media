use super::{
    Submit, batches,
    progress::{identity, suspend, take},
    repetition, translation_client,
};
use crate::infrastructure::rpc::mymedia::translation::v1::{TranslateRequest, TranslateResponse};
use crate::{
    infrastructure::translation_client::{Endpoint, Failure, Reply, Request},
    subtitles::YIELD,
};
use axum::{Json, Router, body::Bytes, http::StatusCode, response::IntoResponse, routing::post};
use buffa::Message;
use reqwest::Client;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use subtitle_core::providers;
use subtitle_core::{Cue, Work};
use tokio::net::TcpListener;
use translation_core::{BATCH, JOB_SPLITS};

fn rpc_reply(response: TranslateResponse) -> axum::response::Response {
    (
        [("content-type", "application/proto")],
        response.encode_to_vec(),
    )
        .into_response()
}

fn synthetic(count: i64) -> Vec<Cue> {
    (1..=count)
        .map(|i| Cue {
            text: i.to_string(),
            start: i * 1000,
            end: i * 1000 + 900,
        })
        .collect()
}

struct Fixture {
    client: Client,
    endpoint: Endpoint,
    calls: Vec<(usize, usize)>,
    total: usize,
}

impl Submit for Fixture {
    async fn submit(&mut self, _: &str, request: &Request) -> Work<Result<Reply, Failure>> {
        assert!(request.subtitle);
        assert_eq!(request.target_language, "zh-TW");
        let first: usize = request.texts[0].parse().unwrap();
        let after = first + request.texts.len();
        self.calls.push((first, request.texts.len()));
        assert_eq!(
            request.texts,
            (first..after).map(|i| i.to_string()).collect::<Vec<_>>()
        );
        let context = request.context.as_ref().unwrap();
        assert_eq!(
            context.previous,
            (first.saturating_sub(3).max(1)..first)
                .map(|i| (i.to_string(), format!("譯文{i}")))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            context.next,
            (after..=self.total)
                .take(2)
                .map(|i| i.to_string())
                .collect::<Vec<_>>()
        );
        Ok(self.endpoint.send(&self.client, request).await)
    }
}

#[tokio::test]
async fn bare_gateway_rejection_splits_the_affected_window_and_restores_normal_throughput() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut fixture = Fixture {
        endpoint: Endpoint::test_loopback(listener.local_addr().unwrap()),
        client: Client::builder().no_proxy().build().unwrap(),
        calls: Vec::new(),
        total: 558,
    };
    let app = Router::new().route(
        "/mymedia.translation.v1.TranslationService/Translate",
        post(|body: Bytes| async move {
            let request = TranslateRequest::decode_from_slice(&body).unwrap();
            if request.texts[0] == "445" && request.texts.len() == 12 {
                return StatusCode::BAD_GATEWAY.into_response();
            }
            let lines: Vec<_> = request.texts.iter().map(|n| format!("譯文{n}")).collect();
            rpc_reply(TranslateResponse {
                translations: lines,
                proofread: true,
                ..Default::default()
            })
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut cues = synthetic(558);
    let key = blake3::hash(b"synthetic-gateway");
    assert!(
        batches(&mut cues, "zh-TW", Some(key), true, &mut fixture)
            .await
            .unwrap()
    );
    assert_eq!(fixture.calls.len(), 558usize.div_ceil(BATCH) + 2);
    assert_eq!(
        fixture.calls[36..41],
        [(433, 12), (445, 12), (445, 6), (451, 6), (457, 12)]
    );
    assert_eq!(fixture.calls.last(), Some(&(553, 6)));
    for (i, cue) in (1..).zip(&cues) {
        assert_eq!((cue.start, cue.end), (i * 1000, i * 1000 + 900));
        assert_eq!(cue.text, format!("譯文{i}"));
    }
    assert!(take(key).is_none());
    server.abort();
}

#[tokio::test]
async fn nested_splits_restore_only_the_valid_prefix_and_keep_small_batch_context() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut fixture = Fixture {
        endpoint: Endpoint::test_loopback(listener.local_addr().unwrap()),
        client: Client::builder().no_proxy().build().unwrap(),
        calls: Vec::new(),
        total: 36,
    };
    let recovered = Arc::new(AtomicBool::new(false));
    let ready = recovered.clone();
    let app = Router::new().route(
        "/mymedia.translation.v1.TranslationService/Translate",
        post(move |body: Bytes| {
            let request = TranslateRequest::decode_from_slice(&body).unwrap();
            let can_translate = ready.load(Ordering::Acquire);
            async move {
                let mut lines: Vec<_> = request.texts.iter().map(|n| format!("譯文{n}")).collect();
                if !can_translate && let Some(i) = request.texts.iter().position(|n| n == "20") {
                    match lines.len() {
                        12 => return rpc_reply(TranslateResponse::default()),
                        6 => {
                            return (
                                StatusCode::BAD_GATEWAY,
                                Json(Failure::test_rpc_error("output_markup", true)),
                            )
                                .into_response();
                        }
                        3 => lines[i] = "<b>changed</b>".into(),
                        2 => lines[i] = "broken\ntext".into(),
                        1 => return StatusCode::BAD_GATEWAY.into_response(),
                        _ => unreachable!(),
                    }
                }
                let checked = request.texts[0] != "19";
                rpc_reply(TranslateResponse {
                    translations: lines,
                    proofread: checked,
                    ..Default::default()
                })
            }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut cues = synthetic(36);
    let key = identity(
        "item",
        "v1",
        "zh-TW",
        fixture.endpoint.cache_identity(),
        &cues,
    );
    assert_eq!(
        batches(&mut cues, "zh-TW", Some(key), true, &mut fixture).await,
        Err(providers::BUSY)
    );
    assert_eq!(
        fixture.calls,
        [
            (1, 12),
            (13, 12),
            (13, 6),
            (19, 6),
            (19, 3),
            (19, 1),
            (20, 2),
            (20, 1)
        ]
    );
    assert_eq!(cues[18].text, "譯文19");
    for (i, cue) in (20..).zip(&cues[19..]) {
        assert_eq!(cue.text, i.to_string());
    }
    recovered.store(true, Ordering::Release);
    fixture.calls.clear();
    let mut resumed = synthetic(36);
    let key = identity(
        "item",
        "v1",
        "zh-TW",
        fixture.endpoint.cache_identity(),
        &resumed,
    );
    assert!(
        !batches(&mut resumed, "zh-TW", Some(key), true, &mut fixture)
            .await
            .unwrap()
    );
    assert_eq!(fixture.calls, [(20, 5), (25, 12)]);
    assert_eq!(resumed[35].text, "譯文36");
    server.abort();
}

struct BadMarkup {
    calls: usize,
    veto: bool,
}

impl Submit for BadMarkup {
    async fn submit(&mut self, _: &str, request: &Request) -> Work<Result<Reply, Failure>> {
        self.calls += 1;
        let mut lines = request.texts.clone();
        if lines.len() == BATCH {
            lines[BATCH - 1] = "<i>changed</i>".into();
        }
        Ok(Ok(serde_json::from_value(
            json!({"translations":lines,"retryable":!self.veto}),
        )
        .unwrap()))
    }
}

#[tokio::test]
async fn caps_adaptive_requests_and_never_splits_manual_private_or_vetoed_batches() {
    for (adaptive, automatic, veto, expected) in [
        (false, false, false, 1),
        (false, true, false, 1),
        (true, true, true, 1),
        (true, true, false, JOB_SPLITS * 3 + 1),
    ] {
        let mut cues = synthetic(120);
        let key = automatic.then(|| blake3::hash(format!("bounded-{adaptive}-{veto}").as_bytes()));
        let mut submit = BadMarkup { calls: 0, veto };
        assert!(
            batches(&mut cues, "zh-TW", key, adaptive, &mut submit)
                .await
                .is_err()
        );
        assert_eq!(submit.calls, expected);
        if let Some(key) = key {
            let _ = take(key);
        }
    }
}

#[test]
fn resumes_only_the_same_input_and_restores_original_translation_pairs() {
    let mut cues: Vec<_> = (0..14)
        .map(|i| Cue {
            text: format!("line {i}"),
            start: i * 1000,
            end: i * 1000 + 900,
        })
        .collect();
    let endpoint: [&[u8]; 4] = [b"url", b"token", b"", b""];
    let key = identity("id", "v1", "zh-TW", endpoint, &cues);
    for other in [
        identity("id2", "v1", "zh-TW", endpoint, &cues),
        identity("id", "v2", "zh-TW", endpoint, &cues),
        identity("id", "v1", "zh-CN", endpoint, &cues),
        identity("id", "v1", "zh-TW", [b"url", b"changed", b"", b""], &cues),
        identity(
            "id",
            "v1",
            "zh-TW",
            [b"url", b"token", b"alt", b"alt-key"],
            &cues,
        ),
        identity("id", "v1", "zh-TW", endpoint, &cues[..13]),
    ] {
        assert_ne!(key, other);
    }
    cues[13].text.push('!');
    assert_ne!(key, identity("id", "v1", "zh-TW", endpoint, &cues));
    cues[13].text.pop();
    let translated: Vec<_> = (0..12)
        .map(|i| Cue {
            text: format!("第{i}行"),
            start: 0,
            end: 1,
        })
        .collect();
    suspend(key, &translated, false);
    let mut context = Vec::new();
    assert_eq!(
        take(key).unwrap().restore(&mut cues, &mut context),
        (12, false)
    );
    assert!(take(key).is_none());
    assert_eq!(context.len(), 3);
    assert_eq!(context[0], ("line 9".into(), "第9行".into()));
    assert_eq!(cues[11].text, "第11行");
    assert_eq!(cues[12].text, "line 12");
    assert_eq!(cues[11].start, 11000);
}

struct YieldAfterReply {
    next: usize,
    yield_at: Option<usize>,
}

impl Submit for YieldAfterReply {
    async fn submit(&mut self, _: &str, request: &Request) -> Work<Result<Reply, Failure>> {
        assert_eq!(request.texts[0], self.next.to_string());
        if self.yield_at == Some(self.next) {
            return Err(YIELD);
        }
        let context = request.context.as_ref().unwrap();
        assert_eq!(
            context.previous,
            (self.next.saturating_sub(3).max(1)..self.next)
                .map(|n| (n.to_string(), format!("译文{n}")))
                .collect::<Vec<_>>()
        );
        self.next += request.texts.len();
        let translated: Vec<_> = request
            .texts
            .iter()
            .map(|line| format!("译文{line}"))
            .collect();
        Ok(Ok(serde_json::from_value(
            json!({"translations":translated, "proofread":true}),
        )
        .unwrap()))
    }
}

#[tokio::test]
async fn yields_after_a_validated_batch_and_resumes_without_resubmitting_it() {
    for adaptive in [true, false] {
        let key = blake3::hash(format!("yield-after-two-{adaptive}").as_bytes());
        let mut service = YieldAfterReply {
            next: 1,
            yield_at: Some(25),
        };
        let mut first = synthetic(29);
        assert_eq!(
            batches(&mut first, "zh", Some(key), adaptive, &mut service).await,
            Err(YIELD)
        );
        assert_eq!(first[23].text, "译文24");
        assert_eq!(first[24].text, "25");
        service.yield_at = None;
        let mut second = synthetic(29);
        assert!(
            batches(&mut second, "zh", Some(key), adaptive, &mut service)
                .await
                .unwrap()
        );
        assert_eq!(service.next, 30);
        assert!(take(key).is_none());
        for (n, cue) in (1..).zip(second) {
            assert_eq!(cue.text, format!("译文{n}"));
        }
    }
}

#[tokio::test]
async fn subtitle_translation_reuses_the_transport_between_jobs() {
    let (left, right) = tokio::join!(translation_client(), translation_client());
    assert!(std::ptr::eq(left.unwrap(), right.unwrap()));
}

struct LoopingTranslator {
    calls: Vec<usize>,
    recover: bool,
}

impl Submit for LoopingTranslator {
    async fn submit(&mut self, _: &str, request: &Request) -> Work<Result<Reply, Failure>> {
        self.calls.push(request.texts.len());
        let translations = if self.recover && request.texts.len() < BATCH {
            request
                .texts
                .iter()
                .map(|n| format!("不同的译文{n}"))
                .collect()
        } else {
            vec!["重复的翻译".to_owned(); request.texts.len()]
        };
        Ok(Ok(Reply {
            translations,
            proofread: true,
            retryable: None,
        }))
    }
}

#[tokio::test]
async fn repeated_translations_are_split_before_they_can_poison_context() {
    let mut service = LoopingTranslator {
        calls: Vec::new(),
        recover: true,
    };
    let mut cues = synthetic(12);
    for cue in &mut cues {
        cue.start *= 3;
        cue.end *= 3;
    }
    batches(&mut cues, "zh", None, true, &mut service)
        .await
        .unwrap();
    assert_eq!(service.calls, [12, 6, 6]);
    assert_eq!(cues[11].text, "不同的译文12");
}

#[tokio::test]
async fn repeated_translation_cannot_cross_a_restored_prefix() {
    let mut service = LoopingTranslator {
        calls: Vec::new(),
        recover: false,
    };
    let mut cues = synthetic(15);
    for cue in &mut cues {
        cue.start *= 3;
        cue.end *= 3;
    }
    let key = blake3::hash(b"repeated-translation-prefix");
    let mut prefix = cues[..12].to_vec();
    for cue in &mut prefix[7..] {
        cue.text = "重复的翻译".into();
    }
    suspend(key, &prefix, true);
    let err = batches(&mut cues, "zh", Some(key), true, &mut service)
        .await
        .unwrap_err();
    assert_eq!(err, repetition::TRANSLATION);
    assert_eq!(service.calls, [3, 1]);
    assert_eq!(cues[12].text, "13");
    let _ = take(key);
}
