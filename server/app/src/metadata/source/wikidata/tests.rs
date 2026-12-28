use super::{exact_movie, fields, languages};
use crate::metadata::source::Source;
use axum::{Json, Router, extract::Query, http::StatusCode, response::IntoResponse, routing::get};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tokio::net::TcpListener;

fn film(id: &str) -> Value {
    let claim = |value: Value| json!({"mainsnak":{"datavalue":{"value":value}}});
    json!({
        "id":id,
        "sitelinks":{"enwiki":{"site":"enwiki","title":"Sintel"}},
        "labels":{"zh-hans":{"value":"辛特尔"},"zh-hant":{"value":"辛特爾"},"mul":{"value":"Sintel"}},
        "descriptions":{"en":{"value":"2010 computer-generated short film"}},
        "claims":{
            "P31":[claim(json!({"id":"Q17517379"}))],
            "P1476":[claim(json!({"text":"Sintel","language":"en"}))],
            "P577":[claim(json!({"time":"+2010-09-27T00:00:00Z","precision":11}))],
            "P345":[claim(json!("tt1727587"))]
        }
    })
}

#[test]
fn requires_film_title_and_precise_release_year() {
    let mut item = film("Q925587");
    assert!(exact_movie(&item, "辛特尔", "2010", None));
    assert!(exact_movie(&item, " sintel ", "2010", None));
    assert!(!exact_movie(&item, "Sintel", "2011", None));
    assert!(!exact_movie(&item, "Sin", "2010", None));
    assert!(!exact_movie(
        &item,
        "辛特爾",
        "2010",
        Some(&languages("zh-CN"))
    ));
    item["claims"]["P580"] = item["claims"]["P577"].clone();
    item["claims"]["P577"][0]["mainsnak"]["datavalue"]["value"]["precision"] = json!(8);
    assert!(!exact_movie(&item, "Sintel", "2010", None));
    item = film("Q925587");
    item["claims"]["P31"][0]["rank"] = json!("deprecated");
    assert!(!exact_movie(&item, "Sintel", "2010", None));
}

#[test]
fn selects_each_localized_field_independently_and_preserves_originals() {
    let item = film("Q925587");
    let simplified = fields(&item, "Q925587", "zh-CN").unwrap();
    assert_eq!(simplified["title"], "辛特尔");
    assert_eq!(simplified["summary"], "2010 computer-generated short film");
    assert_eq!(simplified["original"], "Sintel");
    assert_eq!(simplified["date"], "2010-09-27");
    assert_eq!(simplified["imdb"], "tt1727587");
    assert_eq!(simplified["_enwiki"], "Sintel");
    let traditional = fields(&item, "Q925587", "zh-TW").unwrap();
    assert_eq!(traditional["title"], "辛特爾");
    assert_eq!(traditional["_titleLocale"], "zh-TW");
    let mut generic = item.clone();
    generic["labels"] = json!({"zh":{"value":"辛特尔"}});
    assert!(
        fields(&generic, "Q925587", "zh-TW")
            .unwrap()
            .get("_titleLocale")
            .is_none()
    );
    assert_eq!(
        fields(&item, "Q925587", "en-US").unwrap()["title"],
        "Sintel"
    );
    assert!(fields(&item, "Q999", "zh-CN").is_err());
}

#[test]
fn generic_chinese_display_text_uses_the_library_script_without_rewriting_identity() {
    let original = "鐵扇公主";
    let mut item = film("Q2143858");
    item["labels"] = json!({"zh":{"value":original}});
    item["descriptions"] = json!({"zh":{"value":"一部關於鐵扇公主的動畫電影。"}});
    item["claims"]["P1476"][0]["mainsnak"]["datavalue"]["value"] =
        json!({"language":"zh","text":original});
    item["claims"]["P577"][0]["mainsnak"]["datavalue"]["value"]["time"] =
        json!("+1941-11-19T00:00:00Z");
    item["claims"].as_object_mut().unwrap().remove("P345");
    item["sitelinks"] = json!({});
    for locale in ["zh-CN", "zh-Hans", "zh"] {
        let data = fields(&item, "Q2143858", locale).unwrap();
        assert_eq!(data["title"], "铁扇公主");
        assert_eq!(data["summary"], "一部关于铁扇公主的动画电影。");
        assert_eq!(data["original"], original);
        assert_eq!(data["wikidata"], "Q2143858");
        assert_eq!(data["date"], "1941-11-19");
        assert!(data.get("_titleLocale").is_none());
    }
    assert!(exact_movie(&item, original, "1941", None));
    assert!(!exact_movie(&item, "铁扇公主", "1941", None));
    let unchanged = fields(&item, "Q2143858", "en-US").unwrap();
    assert_eq!(unchanged["title"], original);
    assert_eq!(unchanged["summary"], item["descriptions"]["zh"]["value"]);
    item["labels"] = json!({});
    assert_eq!(
        fields(&item, "Q2143858", "zh-CN").unwrap()["title"],
        original
    );
}

#[test]
fn region_and_script_labels_win_independently_and_generic_labels_keep_their_origin() {
    let mut item = film("Q925587");
    item["labels"] = json!({"zh":{"value":"辛特尔"}});
    item["descriptions"] = json!({"zh":{"value":"动画电影。"}});
    for locale in ["zh-TW", "zh-HK", "zh-Hant", "zh_Hant_TW"] {
        let data = fields(&item, "Q925587", locale).unwrap();
        assert_eq!(data["title"], "辛特爾");
        assert_eq!(data["summary"], "動畫電影。");
        assert_eq!(data["original"], "Sintel");
        assert!(data.get("_titleLocale").is_none());
    }
    item["labels"]["zh-hans"] = json!({"value":"简体片名"});
    item["labels"]["zh-cn"] = json!({"value":"地区片名"});
    item["descriptions"]["zh-hant"] = json!({"value":"繁體簡介"});
    let read = |locale| fields(&item, "Q925587", locale).unwrap();
    assert_eq!(read("zh-CN")["title"], "地区片名");
    assert_eq!(read("zh")["title"], "简体片名");
    assert_eq!(read("zh-TW")["summary"], "繁體簡介");
    assert_eq!(read("zh-TW")["title"], "辛特爾");
    item["labels"] = json!({"ja":{"value":"鐵扇公主"}});
    item["descriptions"] = json!({"zh":{"value":"鐵扇の物語"}});
    let foreign = fields(&item, "Q925587", "zh-CN").unwrap();
    assert_eq!(foreign["title"], "鐵扇公主");
    assert_eq!(foreign["summary"], "鐵扇の物語");
}

#[test]
fn keeps_real_descriptions_and_requires_a_film_with_an_english_sitelink() {
    let mut item = film("Q925587");
    item["descriptions"] = json!({});
    let mapped = |v: &Value| fields(v, "Q925587", "en-US").unwrap();
    assert_eq!(mapped(&item)["_enwiki"], "Sintel");
    item["descriptions"]["en"] = json!({"value":"A young traveller searches for her companion."});
    assert!(mapped(&item).get("_enwiki").is_none());
    item["descriptions"] = json!({});
    item["sitelinks"]["enwiki"]["site"] = json!("dewiki");
    assert!(mapped(&item).get("_enwiki").is_none());
    item["sitelinks"]["enwiki"]["site"] = json!("enwiki");
    item["claims"]["P31"][0]["rank"] = json!("deprecated");
    assert!(mapped(&item).get("_enwiki").is_none());
}

#[tokio::test]
async fn established_wikidata_id_uses_the_same_entity_in_the_library_language() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let source = Source {
        name: "wikidata".into(),
        base: format!("http://{}", listener.local_addr().unwrap()),
        cache: None,
        batch: None,
        key: String::new(),
        lang: "zh-TW".into(),
        kind: "movie".into(),
    };
    let app = Router::new()
        .route(
            "/wiki/Special:EntityData/{file}",
            get(|| async { StatusCode::BAD_GATEWAY }),
        )
        .route(
            "/w/api.php",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                assert_eq!(q["action"], "wbgetentities");
                assert_eq!(q["sitefilter"], "enwiki");
                assert!(q["languages"].contains("zh-hant"));
                let id = q["ids"].as_str();
                let item = match id {
                    "Q925587" => film(id),
                    "Q1" => film("Q2"),
                    "Q2" => json!({"id":id,"missing":"","claims":{}}),
                    _ => json!({"labels":{"en":{"value":"Missing identity"}}}),
                };
                Json(json!({"entities":{(id):item}}))
            }),
        );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let data = source.detail("Q925587", "", "", "").await.unwrap();
    assert_eq!(data["wikidata"], "Q925587");
    assert_eq!(data["title"], "辛特爾");
    assert_eq!(data["_titleLocale"], "zh-TW");
    for id in ["Q1", "Q2", "Q3"] {
        assert!(source.detail(id, "", "", "").await.is_err(), "{id}");
    }
    server.abort();
}

#[tokio::test]
async fn only_a_single_wikidata_hit_can_use_the_entity_download_after_an_outage() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let source = Source {
        name: "wikidata".into(),
        base: format!("http://{}", listener.local_addr().unwrap()),
        cache: None,
        batch: None,
        key: String::new(),
        lang: "zh-CN".into(),
        kind: "movie".into(),
    };
    let calls = Arc::new(AtomicUsize::new(0));
    let attempts = calls.clone();
    let app = Router::new()
        .route(
            "/w/api.php",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                if q["action"] == "query" {
                    let mut rows = vec![json!({"title":"Q925587"})];
                    if q["srsearch"].contains("Sintel") {
                        rows.push(json!({"title":"Q2"}));
                    }
                    return Json(json!({"query":{"search":rows}})).into_response();
                }
                StatusCode::BAD_GATEWAY.into_response()
            }),
        )
        .route(
            "/wiki/Special:EntityData/Q925587.json",
            get(move || {
                attempts.fetch_add(1, Ordering::Relaxed);
                async { Json(json!({"entities":{"Q925587":film("Q925587")}})) }
            }),
        );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    assert!(source.wikidata_movie("Sintel", "2010").await.is_err());
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    let answer = source
        .wikidata_movie("辛特尔", "2010")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(answer.0, "Q925587");
    assert!(
        source
            .wikidata_movie("辛特尔", "2011")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        source
            .wikidata_movie("辛特爾", "2010")
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(calls.load(Ordering::Relaxed), 3);
    server.abort();
}

#[tokio::test]
async fn movie_search_rejects_ambiguous_or_incomplete_batches() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let source = Source {
        name: "wikidata".into(),
        base: format!("http://{}", listener.local_addr().unwrap()),
        cache: None,
        batch: None,
        key: String::new(),
        lang: "zh-CN".into(),
        kind: "movie".into(),
    };
    let app = Router::new().route(
        "/w/api.php",
        get(|Query(q): Query<HashMap<String, String>>| async move {
            Json(if q["action"] == "query" {
                let query = &q["srsearch"];
                assert!(query.contains("P31=Q17517379"));
                if query.starts_with("\"辛特尔\"") {
                    json!({"query":{"search":[{"title":"Q925587"}]}})
                } else if query.starts_with("\"sintel\"") {
                    json!({"continue":{"sroffset":8},"query":{"search":[{"title":"Q925587"}]}})
                } else {
                    json!({"query":{"search":[{"title":"Q925587"},{"title":"Q2"}]}})
                }
            } else {
                assert_eq!(q["action"], "wbgetentities");
                assert_eq!(q["sitefilter"], "enwiki");
                assert!(q["props"].contains("sitelinks"));
                assert!(q["languages"].contains("zh-hans"));
                json!({"entities":{"Q925587":film("Q925587"),"Q2":film("Q2")}})
            })
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let (id, data) = source
        .wikidata_movie("辛特尔", "2010")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(id, "Q925587");
    assert_eq!(data["title"], "辛特尔");
    for (title, year) in [
        ("辛特尔", "2011"),
        ("Sintel", "2010"),
        ("sintel", "2010"),
        ("辛特尔", ""),
        ("/private/name", "2010"),
    ] {
        assert!(source.wikidata_movie(title, year).await.unwrap().is_none());
    }
    server.abort();
}

#[test]
fn movie_links_require_one_valid_active_id_per_service() {
    let mut item = film("Q925587");
    let claim = |id: &str| json!({"mainsnak":{"datavalue":{"value":id}}});
    item["claims"]["P4947"] = json!([claim("12"), claim("13")]);
    item["claims"]["P5732"] = json!([claim("42"), claim("42")]);
    let data = fields(&item, "Q925587", "en").unwrap();
    assert_eq!(data["_brief"], true);
    assert!(data["_movieLinks"]["tmdb"].is_null());
    assert_eq!(data["_movieLinks"]["bangumi"], "42");
    item["claims"]["P4947"][1]["rank"] = json!("deprecated");
    item["claims"]["P5732"] = json!([claim("../42")]);
    let data = fields(&item, "Q925587", "en").unwrap();
    assert_eq!(data["_movieLinks"]["tmdb"], "12");
    assert!(data["_movieLinks"]["bangumi"].is_null());
    item["claims"]["P31"][0]["rank"] = json!("deprecated");
    assert!(fields(&item, "Q925587", "en").unwrap()["_movieLinks"].is_null());
}
