use crate::{
    Acquisition, catalog, downloads, entries, feeds, model, now, quality, releases, rows, var,
};
use mymedia_subscriptions::network::fetch;
use serde_json::json;
use std::{fs, os::unix::fs::PermissionsExt, path::Path, sync::Arc};
use tempfile::TempDir;

// Only compiled by cargo test. The gateway test uses the real router and engine.
pub fn fixture() -> bool {
    var("MYMEDIA_TEST_GATEWAY") == "1"
}
#[test]
fn gateway_fixture() {
    if !fixture() {
        return;
    }
    assert_eq!(var("PREVIEW"), "1");
    assert_eq!(var("MYMEDIA_BIND"), "127.0.0.1:0");
    assert!(
        var("QB_URL").is_empty() && !var("STATE").is_empty() && !Path::new(&var("STATE")).exists()
    );
    crate::main().unwrap()
}
pub fn service(temp: &TempDir, preview: bool, private: bool) -> Arc<Acquisition> {
    Acquisition::open(
        temp.path().join("state.json"),
        "test-secret-0123456".into(),
        preview,
        private,
    )
    .unwrap()
    .0
}
#[test]
fn old_state_round_trips_and_preserves_unknown_fields() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("state.json");
    let row = json!({"title":"北岸","kind":"anime","feeds":[{"url":"https://anibt.net/rss/anime.xml?bgmId=123&groupSlug=xx","offset":1}]});
    let mut show = model::build(&row, true, false).unwrap();
    // This value previously lost one ULP on importing Python's JSON timestamps.
    let stamp = 1_798_387_234.000_002_1_f64;
    show["updated"] = json!(stamp);
    fs::write(
        &path,
        json!({"live":false,"shows":{"k":show},"future":{"a":12}}).to_string(),
    )
    .unwrap();
    let app = service(&temp, true, false);
    assert!(Acquisition::open(path.clone(), String::new(), true, false).is_err());
    app.command("toggle", &json!({"keys":["k"],"enabled":false}))
        .unwrap();
    assert_eq!(
        app.read()["shows"]["k"]["feeds"][0]["url"],
        model::feed(123)
    );
    assert!(
        app.command("toggle", &json!({"keys":["k","missing"],"enabled":true}))
            .is_err()
    );
    assert!(app.command("start", &json!({})).is_err());
    drop(app);
    let app = service(&temp, true, false);
    assert_eq!(app.read()["future"]["a"], 12);
    assert_eq!(app.read()["shows"]["k"]["updated"].as_f64(), Some(stamp));
    assert_eq!(app.read()["shows"]["k"]["enabled"], false);
    assert_eq!(
        fs::metadata(path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}
#[test]
fn rejects_corrupt_or_live_preview_state() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("state.json");
    for bytes in ["{", r#"{"live":true,"shows":{}}"#] {
        fs::write(&path, bytes).unwrap();
        assert!(Acquisition::open(path.clone(), String::new(), true, true).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), bytes)
    }
}
#[test]
fn imports_atomically_and_rejects_path_traversal() {
    let tmp = TempDir::new().unwrap();
    let app = service(&tmp, true, false);
    let old = json!({"title":"作品","url":"https://example.org/rss","season":2,"enable":true,"downloadNew":true,"currentEpisodeNumber":4,"weekLabel":"星期二","bgmUrl":"https://bgm.tv/subject/15"});
    assert!(app.command("import", &json!({"rows":[old,old]})).is_err());
    assert_eq!(app.read()["shows"], json!({}));
    app.command("import", &json!({"rows":[old]})).unwrap();
    let state = app.read();
    let (_, v) = entries(&state["shows"]).next().unwrap();
    assert_eq!(v["start"], 5);
    assert_eq!(v["day"], 2);
    assert_eq!(v["bgm"], 15);
    assert!(
        model::build(
            &json!({"title":"../file","feeds":[{"url":"https://example.org/"}]}),
            true,
            true
        )
        .is_err()
    );
    assert!(
        model::build(
            &json!({"title":"test","feeds":[{"url":"http://localhost/"}]}),
            true,
            true
        )
        .is_err()
    );
}
#[test]
fn private_projection_does_not_leak_internal_fields() {
    let temp = TempDir::new().unwrap();
    let app = service(&temp, false, true);
    let mut st = app.read();
    st["shows"]["k"] = model::build(
        &json!({"kind":"av","title":"Demo123","ref":"av:DEMO-123"}),
        false,
        true,
    )
    .unwrap();
    st["jobs"]["tag"] = json!({"key":"k","tag":"tag","kind":"av","state":"完成","path":"secret","url":"secret","hash":"secret","n":1,"_watch":"secret"});
    st["status"]["k"] = json!({"errors":["secret"],"decisions":["secret"]});
    st["history"]["k"]["1"] = json!({"path":"secret","url":"secret","identity":[1,2,3],"device":4});
    app.commit(&st).unwrap();
    for compact in [true, false] {
        let view = app.snapshot(&json!({"compact":compact,"_readiness":true}));
        assert!(!view.to_string().contains("secret"));
        assert_eq!(view["_deliveries"], json!({}));
        assert_eq!(view.get("status").is_none(), compact);
    }
    assert!(app.snapshot(&json!({})).get("_deliveries").is_none());
    drop(app);
    let view = service(&temp, false, false).snapshot(&json!({"_readiness":true}));
    assert_eq!(view["items"], json!([]));
    assert_eq!(view["jobs"], json!({}));
    assert_eq!(view["_deliveries"], json!({}));
}
#[test]
fn matches_release_identity_before_ranking() {
    let movie = json!({"kind":"movie","title":"The Bay","year":2025,"ref":"tmdb:1"});
    assert_eq!(releases::number(&movie, "The.Bay.2025.1080p"), Some(1));
    for t in [
        "The Bay 2024",
        "The Bay 2025 [tmdbid=2]",
        "The Bay 2025 trailer",
        "The Bay 2025 S01E04",
    ] {
        assert_eq!(releases::number(&movie, t), None)
    }
    let show = json!({"kind":"series","title":"Test","season":2});
    assert_eq!(releases::number(&show, "Test S02E03 1080p"), Some(3));
    for title in ["Test S01E03", "Test S02E03-E04", "Other S02E03"] {
        assert_eq!(releases::number(&show, title), None)
    }
    assert_eq!(model::code("fc2_ppv_12345").unwrap(), "FC2-PPV-12345");
    assert!(model::code("DEMO-123 trailer").is_err());
}
#[test]
fn parses_anibt_feed_and_ignores_untrusted_links() {
    let data=br#"<rss xmlns:a="https://anibt.net/xmlns/rss/1.0/"><channel><item><title>[Group] Test - 03 [1080p]</title><a:releaseId>rel_demo</a:releaseId><link>http://127.0.0.1/</link></item></channel></rss>"#;
    let list = feeds::parse(data).unwrap();
    assert_eq!(list[0]["ep"], 3);
    assert_eq!(
        list[0]["url"],
        "https://anibt.net/api/torrent/rel_demo.torrent"
    );
    assert!(feeds::parse(b"<wrong/>").is_err());
    for url in [
        "https://127.0.0.1/",
        "http://example.org",
        "https://[::1]/",
        "https://192.168.0.1/",
    ] {
        assert!(fetch(url).is_err())
    }
}
#[test]
fn task_ownership_requires_unique_tag_hash_and_path() {
    let hash = "ab".repeat(20);
    let j = json!({"tag":"af-safe","_expected":hash});
    let t = json!({"tags":"other, af-safe","hash":hash,"save_path":"/downloads/media-subscriptions/af-safe","state":"stalledUP","progress":1});
    assert!(
        downloads::task(std::slice::from_ref(&t), &j)
            .unwrap()
            .is_some()
    );
    assert!(downloads::completed(&t));
    assert!(downloads::task(&[t.clone(), t.clone()], &j).is_err());
    for k in ["hash", "save_path"] {
        let mut x = t.clone();
        x[k] = json!("bad");
        assert!(downloads::task(&[x], &j).is_err())
    }
    assert_eq!(
        downloads::magnet(&format!("magnet:?xt=urn:btih:{hash}")),
        Some(hash)
    );
    assert!(downloads::torrent_hash(b"d4:infod4:name1:xee").is_some());
    for data in [&b"d4:infod"[..], b"d4:infode4:infodee", b"d4:infoi2ee"] {
        assert!(downloads::torrent_hash(data).is_none())
    }
}
#[test]
fn quality_queue_respects_pause_and_busy_files() {
    let temp = TempDir::new().unwrap();
    let app = service(&temp, false, false);
    let mut st = app.read();
    let plan = json!({"op":"plan","month":"2026-12"});
    assert_eq!(quality::command(&app, &mut st, &plan).unwrap(), json!({}));
    st["live"] = json!(true);
    assert_eq!(quality::command(&app, &mut st, &plan).unwrap()["due"], true);
    let mut scan = plan.clone();
    scan["ids"] = json!(["a", "b", "a"]);
    assert_eq!(
        quality::command(&app, &mut st, &scan).unwrap()["itemId"],
        "a"
    );
    quality::command(
        &app,
        &mut st,
        &json!({"op":"defer","itemId":"a","busy":true}),
    )
    .unwrap();
    assert_eq!(
        quality::command(&app, &mut st, &plan).unwrap()["itemId"],
        "b"
    );
    assert!(crate::num(&st["_quality"]["retry"]["a"]) > now());
    let mut out = json!({});
    quality::snapshot(&st, &mut out);
    assert_eq!(out["qualityScan"]["total"], 2);
    assert!(rows(&out["upgrades"]).is_empty())
}

#[test]
fn bilingual_series_suggestions_require_a_decimal_and_chinese() {
    assert_eq!(
        catalog::decimal_series("99.9% 的刑辩律师").as_deref(),
        Some("99.9")
    );
    for title in [
        "99.9",
        "9.1234 律师",
        "99.9.0 律师",
        "刑辩律师",
        "99.9 title",
    ] {
        assert!(catalog::decimal_series(title).is_none());
    }
}

#[test]
fn runtime_fixture() {
    if crate::support::runtime() {
        if var("MYMEDIA_TEST_IMPORT") == "1" {
            return crate::compat::start(&["preview".into()]).unwrap();
        }
        assert_eq!(var("MYMEDIA_BIND"), "127.0.0.1:0");
        for key in ["QB_URL", "MYMEDIA_METADATA_URL"] {
            assert!(var(key).is_empty() || var(key).starts_with("http://127.0.0.1:"));
        }
        crate::main().unwrap();
    }
}

#[test]
fn invalid_state_is_never_replaced() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("state.json");
    let error = || {
        Acquisition::open(path.clone(), String::new(), false, false)
            .err()
            .unwrap()
    };
    for (input, message) in [
        (json!({}), "订阅状态无效"),
        (json!({"shows":{}}), "订阅状态无效"),
        (json!({"shows":{},"live":false,"jobs":[]}), "订阅状态无效"),
        (json!({"shows":{},"live":false,"events":{}}), "订阅记录无效"),
        (
            json!({"shows":{},"live":false,"outbox":null}),
            "订阅记录无效",
        ),
    ] {
        fs::write(&path, input.to_string()).unwrap();
        assert_eq!(error(), message);
        assert_eq!(fs::read_to_string(&path).unwrap(), input.to_string());
    }
    assert!(Acquisition::open(path.join("x"), String::new(), false, false).is_err());
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(error(), "无法读取订阅状态");
    fs::remove_file(path.with_extension("lock")).unwrap();
    fs::create_dir(path.with_extension("lock")).unwrap();
    assert_eq!(error(), "状态锁不可用");
    let mut items = json!([1]);
    crate::remove(&mut items, "missing");
    assert_eq!(items, json!([1]));
}

#[tokio::test]
async fn request_worker_failure_returns_sanitized_error() {
    let temp = TempDir::new().unwrap();
    let service = service(&temp, true, false);
    let target = service.clone();
    assert!(
        std::thread::spawn(move || {
            let _guard = target.state.write().unwrap();
            panic!("sensitive internal cause");
        })
        .join()
        .is_err()
    );
    let error = crate::compat::Gateway(service)
        .dispatch("state".into(), "{}")
        .await
        .unwrap_err();
    assert_eq!(error.code, connectrpc::ErrorCode::Internal);
    assert_eq!(error.message.as_deref(), Some("订阅操作失败"));
}
