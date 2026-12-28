use super::season::{numbered_link, season_page};
use super::{identifier, matches_title, start_year};
use crate::metadata::source::{Source, WIKIDATA};
use axum::{Json, Router, extract::Query, http::HeaderMap, routing::get};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Instant;
use tokio::net::TcpListener;

fn source(provider: &str, base: &str) -> Source {
    Source {
        name: provider.into(),
        lang: "zh-CN".into(),
        kind: "tv".into(),
        base: base.into(),
        key: String::new(),
        cache: None,
        batch: Some(("series-test".to_owned(), Instant::now())),
    }
}

fn claim(value: Value) -> Value {
    json!({"mainsnak":{"datavalue":{"value":value}}})
}

fn ordinal_claim(id: &str, n: &str) -> Value {
    let mut link = claim(json!({"id":id}));
    link["qualifiers"] = json!({"P1545":[{"datavalue":{"value":n}}]});
    link
}

#[test]
fn requires_reciprocal_season_links_with_a_single_explicit_ordinal() {
    let episode = ordinal_claim("Q23", "1");
    let mut work = json!({"claims":{"P527":[ordinal_claim("Q24","2"),episode]}});
    assert_eq!(numbered_link(&work, "P527", 1), Some("Q23"));
    assert!(numbered_link(&work, "P527", 3).is_none());
    work["claims"]["P527"][0] = ordinal_claim("Q24", "1");
    assert!(numbered_link(&work, "P527", 1).is_none());
    work["claims"]["P527"][0]["rank"] = json!("deprecated");
    assert_eq!(numbered_link(&work, "P527", 1), Some("Q23"));
    work["claims"]["P527"][1]["qualifiers"]["P1545"] =
        json!([{"datavalue":{"value":"1"}},{"datavalue":{"value":"2"}}]);
    assert!(numbered_link(&work, "P527", 1).is_none());
    let mut linked = json!({
        "claims":{"P31":[claim(json!({"id":"Q3464665"}))],"P179":[ordinal_claim("Q123","1")]},
        "sitelinks":{"zhwiki":{"site":"zhwiki","title":"示例 (第一季)"}}
    });
    assert_eq!(
        season_page(&linked, "Q123", 1).as_deref(),
        Some("示例 (第一季)")
    );
    assert!(season_page(&linked, "Q123", 2).is_none());
    assert!(season_page(&linked, "Q55", 1).is_none());
    linked["sitelinks"]["zhwiki"]["title"] = json!("https://host.invalid/");
    assert!(season_page(&linked, "Q123", 1).is_none());
}

fn item() -> Value {
    json!({
        "id":"Q1051956",
        "labels":{"zh":{"value":"爱情公寓"},"en":{"value":"iPartment"}},
        "aliases":{"zh-hant":[{"value":"愛情公寓別名"}]},
        "claims":{
            "P31":[claim(json!({"id":"Q5398426"}))],
            "P580":[claim(json!({"time":"+2009-08-05T00:00:00Z","precision":11}))],
            "P345":[claim(json!("tt1862521"))],
            "P8600":[claim(json!("38192"))]
        }
    })
}

#[test]
fn exact_chinese_aliases_require_a_series_and_unambiguous_identifiers() {
    let mut work = item();
    assert!(matches_title(&work, "爱情公寓别名"));
    assert!(!matches_title(&work, "爱情公寓2"));
    assert_eq!(start_year(&work), Some("2009"));
    work["claims"]["P580"][0]["mainsnak"]["datavalue"]["value"]["precision"] = json!(8);
    assert_eq!(start_year(&work), None);
    work["claims"]["P31"] = json!([claim(json!({"id":"Q11424"}))]);
    assert!(!matches_title(&work, "爱情公寓"));
    for (key, fake) in [("P345", "tt1000001"), ("P8600", "9999")] {
        let mut row = item();
        row["claims"][key]
            .as_array_mut()
            .unwrap()
            .push(claim(json!(fake)));
        assert_eq!(identifier(&row, key), None);
        row["claims"][key][1]["rank"] = json!("deprecated");
        assert!(identifier(&row, key).is_some());
        row["claims"][key] = json!([claim(json!("../wrong"))]);
        assert_eq!(identifier(&row, key), None);
    }
}

async fn fixture(
    items: Vec<Value>,
    imdb: &str,
) -> (
    Source,
    Source,
    Arc<AtomicUsize>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let details: serde_json::Map<_, _> = items
        .into_iter()
        .map(|v| (v["id"].as_str().unwrap().to_owned(), v))
        .collect();
    let rows = details
        .keys()
        .map(|id| json!({"title":id}))
        .collect::<Vec<_>>();
    let show =
        json!({"id":38192,"name":"iPartment","premiered":"2009-08-05","externals":{"imdb":imdb}});
    let count = Arc::new(AtomicUsize::new(0));
    let calls = count.clone();
    let wiki = move |headers: HeaderMap, Query(q): Query<HashMap<String, String>>| async move {
        assert!(!headers.contains_key("authorization"));
        if q["action"] == "query" {
            assert!(q["srsearch"].starts_with("\"爱情公寓\" haswbstatement:P31=Q5398426"));
            Json(json!({"query":{"search":rows}}))
        } else {
            assert_eq!(q["props"], "labels|aliases|claims");
            Json(json!({"entities":details}))
        }
    };
    let search = |Query(q): Query<HashMap<String, String>>| async move {
        match q["q"].as_str() {
            "爱情公寓" => Json(json!([])),
            "iPartment" => Json(json!([
                {"show":{"id":4,"externals":{"imdb":"tt9999999"}}},
                {"show":{"id":38192,"externals":{"imdb":"tt1862521"}}}
            ])),
            _ => panic!("unexpected title search"),
        }
    };
    let work = move || async move {
        calls.fetch_add(1, Ordering::Relaxed);
        Json(show)
    };
    let episodes = || async {
        Json(json!([
            {"season":1,"number":1,"type":"regular","name":"婚礼大乱斗","airdate":"2009-08-05",
             "_links":{"show":{"href":"https://api.tvmaze.com/shows/38192"}}},
            {"season":1,"number":2,"type":"regular","name":"同号错剧","airdate":"2009-08-05",
             "_links":{"show":{"href":"https://api.tvmaze.com/shows/123"}}}
        ]))
    };
    let app = Router::new()
        .route("/w/api.php", get(wiki))
        .route("/search/shows", get(search))
        .route("/shows/38192", get(work))
        .route("/shows/38192/episodes", get(episodes));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (
        source("tvmaze", &base),
        source("wikidata", &base),
        count,
        server,
    )
}

#[tokio::test]
async fn chinese_lookup_confirms_both_external_ids_and_reuses_the_work_for_each_episode() {
    for has_maze in [true, false] {
        let mut record = item();
        if !has_maze {
            record["claims"]["P8600"] = json!([]);
        }
        let (tv, wiki, count, server) = fixture(vec![record], "tt1862521").await;
        assert!(
            tv.candidates("爱情公寓", "2009", false)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            tv.tvmaze_by_alias(&wiki, "爱情公寓", "2018")
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(count.load(Ordering::Relaxed), 0);
        for ep in ["1", "2"] {
            let result = tv
                .tvmaze_by_alias(&wiki, "爱情公寓", "2009")
                .await
                .unwrap()
                .unwrap();
            assert_eq!(result.candidate.external_id, "38192");
            assert_eq!(result.candidate.original, "iPartment");
            let mut fields = tv.detail("38192", "1", ep, "").await.unwrap();
            let applied = result.apply(&mut fields, "zh-CN");
            if ep == "2" {
                assert!(applied.is_err());
                continue;
            }
            applied.unwrap();
            assert_eq!(fields["title"], "爱情公寓");
            assert_eq!(fields["episodeTitle"], "婚礼大乱斗");
            assert_eq!(fields["wikidata"], "Q1051956");
            assert_eq!(fields["imdb"], "tt1862521");
        }
        assert_eq!(count.load(Ordering::Relaxed), 1);
        server.abort();
    }
}

#[tokio::test]
async fn refuses_an_ambiguous_alias_or_disagreement_between_the_two_sources() {
    let mut second = item();
    second["id"] = json!("Q2");
    for (items, imdb, details) in [
        (vec![item(), second], "tt1862521", 0),
        (vec![item()], "tt9999999", 1),
    ] {
        let (tv, wiki, count, server) = fixture(items, imdb).await;
        assert!(
            tv.tvmaze_by_alias(&wiki, "愛情公寓", "")
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(count.load(Ordering::Relaxed), details);
        server.abort();
    }
}

#[tokio::test]
#[ignore = "reads public Wikidata and TVmaze metadata for iPartment (2009)"]
async fn live_ipartment_first_episode() {
    let tv = source("tvmaze", "https://api.tvmaze.com");
    let wiki = source("wikidata", WIKIDATA);
    let mut unresolved = Vec::new();
    let direct = tv
        .resolve("", "爱情公寓", "2009", false, &mut unresolved)
        .await
        .unwrap();
    assert!(unresolved.is_empty());
    assert!(direct.as_deref().is_none_or(|id| id == "38192"));
    let work = tv
        .tvmaze_by_alias(&wiki, "爱情公寓", "2009")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(work.candidate.external_id, "38192");
    let mut fields = tv
        .detail(&work.candidate.external_id, "1", "1", "")
        .await
        .unwrap();
    work.apply(&mut fields, "zh-CN").unwrap();
    assert_eq!(fields["imdb"], "tt1862521");
    assert_eq!(fields["title"], "爱情公寓");
    assert_eq!(fields["original"], "iPartment");
    assert_eq!(fields["episodeTitle"], "婚礼大乱斗");
}

#[tokio::test]
#[ignore = "reads public TVmaze, Wikidata and Chinese Wikipedia metadata for one season"]
async fn live_ipartment_episode_summaries() {
    let tv = source("tvmaze", "https://api.tvmaze.com");
    let wiki = source("wikidata", WIKIDATA);
    let mut article = source("wikipedia", "https://zh.wikipedia.org");
    article.lang = "zh".into();
    let work = tv
        .tvmaze_by_alias(&wiki, "爱情公寓", "2009")
        .await
        .unwrap()
        .unwrap();
    let id = work.candidate.external_id.clone();
    let mut work = Some(work);
    let mut seen = HashSet::new();
    for n in 1..=20 {
        let ep = n.to_string();
        let mut fields = tv.detail(&id, "1", &ep, "").await.unwrap();
        if let Some(first) = work.take() {
            first.apply(&mut fields, "zh-CN").unwrap();
        }
        article
            .supplement_chinese_episode(&wiki, &id, &mut fields, "1", &ep)
            .await
            .unwrap_or_else(|| panic!("S01E{n:02} failed"));
        let plot = fields["episodeSummary"].as_str().unwrap();
        assert!(plot.chars().count() > 30 && seen.insert(plot.to_owned()));
        let credit = &fields["_episodeSummarySource"];
        assert!(credit["url"].as_str().is_some_and(|url| {
            url.starts_with("https://zh.wikipedia.org/w/index.php?oldid=")
                && url.ends_with(&format!("#ep{ep}"))
        }));
    }
    assert_eq!(seen.len(), 20);
}
