use super::{exact_movie, fields};
use crate::metadata::source::Source;
use axum::{Json, Router, extract::Query, routing::get};
use serde_json::{Value, json};
use std::collections::HashMap;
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
    assert!(exact_movie(&item, "辛特尔", "2010"));
    assert!(exact_movie(&item, " sintel ", "2010"));
    assert!(!exact_movie(&item, "Sintel", "2011"));
    assert!(!exact_movie(&item, "Sin", "2010"));
    item["claims"]["P580"] = item["claims"]["P577"].clone();
    item["claims"]["P577"][0]["mainsnak"]["datavalue"]["value"]["precision"] = json!(8);
    assert!(!exact_movie(&item, "Sintel", "2010"));
    item = film("Q925587");
    item["claims"]["P31"][0]["rank"] = json!("deprecated");
    assert!(!exact_movie(&item, "Sintel", "2010"));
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
