use super::{Config, send, valid};
use axum::{Json, Router, routing::post};
use serde_json::{Value, json};
use tokio::net::TcpListener;

#[tokio::test]
async fn delivers_tagged_message_to_configured_channel() {
    assert!(!valid("../token"));
    assert!(valid("my-media_1"));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new().route(
        "/notify/demo",
        post(async |Json(v): Json<Value>| {
            assert_eq!(
                v,
                json!({"title":"片屿","body":"测试","type":"success","tag":"media"})
            );
        }),
    );
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut c = Config {
        base,
        key: "demo".into(),
        tag: "media".into(),
        ..Config::default()
    };
    send(&c, "success", "测试").await.unwrap();
    c.key = "missing".into();
    assert!(send(&c, "failure", "测试").await.is_err());
    task.abort();
}
