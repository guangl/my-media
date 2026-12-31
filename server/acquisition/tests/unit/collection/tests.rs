use crate::tests::service;
use serde_json::json;
use std::thread;
use tempfile::tempdir;

#[test]
fn adds_only_selected_missing_movies_and_preserves_existing_subscriptions() {
    let temp = tempdir().unwrap();
    let app = service(&temp, true, false);
    let mut st = app.read();
    st["shows"] = json!({
        "a":{"ref":"tmdb:1","kind":"series"},
        "b":{"ref":"tmdb:2","kind":"movie","enabled":false},
        "c":{"ref":"tmdb:3","kind":"movie"},
        "d":{"ref":"tmdb:4","kind":"movie"}
    });
    st["jobs"] = json!({"j":{"key":"c","state":"排队"}});
    st["status"]["d"] = json!({"finished":true});
    app.commit(&st).unwrap();
    let query = json!({"movies":{
        "tmdb:1":{"title":"电影","year":2025,"poster":"https://image.tmdb.org/t/p/w500/art.jpg"},
        "tmdb:2":{}, "tmdb:3":{}, "tmdb:4":{},
        "tmdb:5":{"title":"","year":2022},
        "tmdb:6":{"title":"未选择","year":2020}
    },"keys":["tmdb:1","tmdb:1","tmdb:2","tmdb:5","tmdb:8"]});
    let result = app.command("collection", &query).unwrap();
    assert_eq!(
        result,
        json!({"states":{
        "tmdb:1":"已订阅","tmdb:2":"已暂停","tmdb:3":"下载中","tmdb:4":"已交付，待匹配","tmdb:5":"缺失","tmdb:6":"缺失"
    },"added":1,"failed":["tmdb:5"],"live":false,"preview":true})
    );
    assert_eq!(app.command("collection", &query).unwrap()["added"], 0);
    assert_eq!(app.read()["shows"].as_object().unwrap().len(), 5);
    assert!(app.command("collection", &json!({})).is_err());
    assert!(app.command("collection", &json!({"keys":[]})).is_err());
    st = app.read();
    assert!(
        st["shows"]
            .as_object()
            .unwrap()
            .values()
            .any(|entry| entry["image"] == "https://image.tmdb.org/t/p/w342/art.jpg")
    );
    st["status"]["d"] = json!({"errors":["source unavailable"]});
    app.commit(&st).unwrap();
    let status = app
        .command("collection", &json!({"keys":[],"movies":{"tmdb:4":{}}}))
        .unwrap();
    assert_eq!(status["states"], json!({"tmdb:4":"订阅异常"}));
    let rejected = app
        .command(
            "collection",
            &json!({"keys":["other","tmdb:7","tmdb:8","tmdb:9"],"movies":{
                "other":{},"tmdb:7":{"ref":"tmdb:6"},"tmdb:8":{"kind":"movie","ref":"tmdb:8"},
                "tmdb:9":{"title":"电影","year":2025}
            }}),
        )
        .unwrap();
    assert_eq!(
        rejected["failed"],
        json!(["other", "tmdb:7", "tmdb:8", "tmdb:9"])
    );

    let writer = app.clone();
    assert!(
        thread::spawn(move || {
            let _lock = writer.writer.lock().unwrap();
            panic!("simulate an interrupted writer")
        })
        .join()
        .is_err()
    );
    assert_eq!(app.command("collection", &query), Err("订阅写入不可用"));
    assert!(
        app.command("collection", &json!({"keys":[],"movies":{}}))
            .is_ok()
    );
}

#[test]
fn interrupted_subscription_transfer_blocks_additions_but_allows_listing() {
    let temp = tempdir().unwrap();
    let app = service(&temp, false, false);
    let worker = app.clone();
    assert!(
        thread::spawn(move || {
            let _lock = worker.subscriptions.lock().unwrap();
            panic!("simulate an interrupted subscription edit")
        })
        .join()
        .is_err()
    );
    let mut request = json!({"movies":{"tmdb:1":{"title":"电影","year":2025}},"keys":["tmdb:1"]});
    assert_eq!(app.collection(&request), Err("订阅写入不可用"));
    request["keys"] = json!([]);
    assert_eq!(
        app.collection(&request).unwrap()["states"]["tmdb:1"],
        "缺失"
    );
}
