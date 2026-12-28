use super::{Input, Model, Service, proofread, same_markup, translate, translations};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use reqwest::Client;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::{net::TcpListener, sync::Semaphore};

#[test]
fn preserves_cue_order_and_rejects_missing_or_unsafe_lines() {
    assert_eq!(
        translations(r#"{"1":" 再见 ","0":"你好"}"#, 2, true).unwrap(),
        ["你好", "再见"]
    );
    for bad in [
        r#"{"1":"错位"}"#,
        r#"{"0":""}"#,
        r#"{"0":"A\nB"}"#,
        r#"{"0":"-->"}"#,
        r#"{"0":"a","1":"b"}"#,
        r#"{"0":null}"#,
    ] {
        assert!(translations(bad, 1, true).is_none());
    }
    assert_eq!(translations(r#"{"0":"A\nB"}"#, 1, false).unwrap(), ["A\nB"]);
}

#[test]
fn checks_html_and_ass_markup_in_order() {
    assert!(same_markup(r"{\an8}<i>Hello</i>", r"{\an8}<i>你好</i>"));
    assert!(!same_markup(r"{\an8}Hello", r"{\an9}你好"));
    assert!(!same_markup("<i>Hello</i>", "你好"));
}

#[tokio::test]
async fn validates_batches_before_reserving_translation_capacity() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let service = Arc::new(Service {
        authorization: "Bearer test".into(),
        slots: Semaphore::new(1),
        client: Client::builder().no_proxy().build().unwrap(),
        model: Model {
            endpoint: format!("http://{}/", listener.local_addr().unwrap())
                .parse()
                .unwrap(),
            model: "fixture".into(),
            api_key: None,
            deepseek_format: true,
        },
    });
    let app = Router::new().route(
        "/",
        post(|Json(body): Json<Value>| async move {
            let payload: Value =
                serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
            let reply = match payload["texts"]["0"].as_str().unwrap() {
                "Hello" if payload["context"]["next"][0] == "Bye" => json!({"0":"你好"}),
                "Home" if payload["fields"][0] == "title" => json!({"0":"家"}),
                "<i>Hello</i>" => json!({"0":"你好"}),
                _ => return Err(StatusCode::SERVICE_UNAVAILABLE),
            };
            Ok(Json(
                json!({"choices":[{"message":{"content":reply.to_string()}}]}),
            ))
        }),
    );
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let input = |value| Json(serde_json::from_value::<Input>(value).unwrap());
    let valid = json!({"target_language":"zh-CN","texts":["Home"],"fields":["title"]});
    let state = State(service.clone());
    assert_eq!(
        translate(state.clone(), HeaderMap::new(), input(valid.clone()))
            .await
            .unwrap_err(),
        StatusCode::UNAUTHORIZED
    );
    let mut headers = HeaderMap::new();
    headers.insert("authorization", "Bearer test".parse().unwrap());
    let send = |value| translate(state.clone(), headers.clone(), input(value));
    let slot = service.slots.acquire().await.unwrap();
    for (key, value) in [
        ("target_language", json!("zh_CN")),
        ("fields", json!(["a", "b"])),
        ("fields", json!(["x".repeat(65)])),
        ("texts", json!([" "])),
        ("texts", json!(["a\0b"])),
        ("texts", json!(["字".repeat(4001)])),
        ("context", json!({"next":["a","b","c"]})),
    ] {
        let mut bad = valid.clone();
        bad[key] = value;
        assert_eq!(send(bad).await.unwrap_err(), StatusCode::BAD_REQUEST);
    }
    for texts in [vec!["x".to_owned(); 25], vec!["字".repeat(4000); 5]] {
        assert_eq!(
            send(json!({"target_language":"zh","texts":texts}))
                .await
                .unwrap_err(),
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        send(valid.clone()).await.unwrap_err(),
        StatusCode::TOO_MANY_REQUESTS
    );
    drop(slot);
    assert_eq!(send(valid).await.unwrap().0["translations"], json!(["家"]));
    let subtitle = |text| json!({"target_language":"zh","texts":[text],"subtitle":true,"context":{"next":["Bye"]}});
    assert_eq!(
        send(subtitle("Hello")).await.unwrap().0["translations"],
        json!(["你好"])
    );
    for text in ["<i>Hello</i>", "unavailable"] {
        assert_eq!(
            send(subtitle(text)).await.unwrap_err(),
            StatusCode::BAD_GATEWAY
        );
    }
    task.abort();
}

#[test]
fn proofread_accepts_only_intact_and_complete_results() {
    let check = |reply: &str| {
        proofread::apply(
            reply,
            vec!["<i>你好</i>".into(), "暂别".into()],
            &["<i>Hello</i>".into(), "Bye".into()],
            true,
        )
    };
    assert_eq!(
        check(r#"{"1":"再见","0":null}"#).unwrap(),
        ["<i>你好</i>", "再见"]
    );
    for reply in [
        r#"{"0":null}"#,
        r#"{"0":"你好","1":null}"#,
        r#"{"0":null,"1":"-->"}"#,
        r#"{"0":null,"1":false}"#,
    ] {
        assert!(check(reply).is_none());
    }
}
