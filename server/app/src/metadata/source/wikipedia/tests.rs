use super::{episode::match_page, movie::plot};
use crate::metadata::source::Source;
use axum::{Json, Router, extract::Query, http::HeaderMap, routing::get};
use serde_json::{Value, json};
use std::collections::HashMap;
use tokio::net::TcpListener;

const ARTICLE: &str = r#"
<table class="infobox ib-tv"><tr><th class="infobox-above summary">Pioneer One</th>
<td><span class="dtstart">2010-06-16</span></td></tr></table>
<div><h2 id="Episodes">Episodes</h2></div>
<table class="wikiepisodetable"><tr><th scope="col">No.</th><th scope="col">Title</th></tr>
<tr class="module-episode-list-row"><th scope="row" id="ep1">1</th>
<td class="summary">"Earthfall (Pilot)"</td><td><span class="dtstart">2010-06-16</span></td></tr>
<tr class="expand-child"><td class="description"><div class="shortSummaryText">A satellite &amp; a <i>test</i> flight.</div></td></tr></table>
<a href="https://www.imdb.com/title/tt1748166/">IMDb</a>"#;

fn fields() -> Value {
    json!({"title":"Pioneer One","date":"2010-06-16","imdb":"tt1748166",
        "episodeTitle":"Earthfall","episodeAirDate":"2010-06-16","summary":"Series synopsis."})
}

fn page(html: &str) -> Value {
    json!({"title":"Pioneer One","revid":12345,"text":html})
}

const PLOT: &str = "A young traveller crosses the mountain to find her missing companion.";

fn film_page() -> Value {
    json!({"query":{"pages":[{"ns":0,"lastrevid":135,"title":"Sintel",
        "pageprops":{"wikibase_item":"Q925587"},
        "extract":format!("Production notes.\n== Plot ==\n{PLOT}\nMore story.\n== Cast ==\nCredits.")}]}})
}

#[test]
fn accepts_only_the_selected_non_redirected_article_and_a_bounded_story_section() {
    let read = |v: &Value| plot(v, "Q925587", "Sintel");
    let (text, credit) = read(&film_page()).unwrap();
    assert_eq!(text, PLOT);
    assert_eq!(
        credit["url"],
        "https://en.wikipedia.org/w/index.php?oldid=135#Plot"
    );
    for (key, value) in [
        ("pageprops", json!({"wikibase_item":"Q925588"})),
        (
            "pageprops",
            json!({"wikibase_item":"Q925587","disambiguation":""}),
        ),
        ("title", json!("Another film")),
        ("ns", json!(1)),
        ("redirect", json!(true)),
        ("lastrevid", json!(0)),
        ("extract", json!(format!("==Production==\n{PLOT}"))),
        (
            "extract",
            json!(format!("== Plot ==\n== Credits ==\n{PLOT}")),
        ),
        ("extract", json!(format!("== Plot ==\n{}", "A".repeat(800)))),
        (
            "extract",
            json!(format!("== Plot ==\n{PLOT} https://example.org.")),
        ),
    ] {
        let mut doc = film_page();
        doc["query"]["pages"][0][key] = value;
        assert!(read(&doc).is_none(), "{key}");
    }
    let mut long = film_page();
    long["query"]["pages"][0]["extract"] =
        json!(format!("== Premise ==\n{}", format!("{PLOT} ").repeat(20)));
    let (excerpt, _) = read(&long).unwrap();
    assert!(excerpt.len() <= 700 && excerpt.ends_with('.'));
}

#[tokio::test]
async fn supplements_a_wikidata_label_only_when_the_article_links_back() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let source = Source {
        name: "wikipedia".into(),
        base: format!("http://{}", listener.local_addr().unwrap()),
        cache: None,
        batch: None,
        lang: "en".into(),
        kind: "tv".into(),
        key: String::new(),
    };
    let app = Router::new().route(
        "/w/api.php",
        get(
            |headers: HeaderMap, Query(q): Query<HashMap<String, String>>| async move {
                assert_eq!(q["titles"], "Sintel");
                assert_eq!(q["ppprop"], "wikibase_item|disambiguation");
                assert!(!headers.contains_key("authorization"));
                Json(film_page())
            },
        ),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut data = json!({"_enwiki":"Sintel","summary":"2010 short film","wikidata":"Q2"});
    assert!(source.supplement_movie_summary(&mut data).await.is_none());
    assert_eq!(data["summary"], "2010 short film");
    data["wikidata"] = json!("Q925587");
    source.supplement_movie_summary(&mut data).await.unwrap();
    assert_eq!(data["summary"], PLOT);
    assert_eq!(data["_summarySource"]["translated"], false);
    server.abort();
}

#[test]
fn rejects_conflicting_episode_or_series_and_malformed_descriptions() {
    let doc = page(ARTICLE);
    for (key, value) in [
        ("imdb", "tt1748167"),
        ("date", "2010-06-17"),
        ("title", "Pioneer"),
        ("episodeAirDate", "2010-06-17"),
        ("episodeTitle", "Other"),
        ("summary", "A satellite & a test flight."),
    ] {
        let mut data = fields();
        data[key] = json!(value);
        assert!(match_page(&doc, &data, 1, 1).is_none(), "{key}");
    }
    assert!(match_page(&doc, &fields(), 1, 2).is_none());
    assert!(match_page(&doc, &fields(), 2, 1).is_none());
    for bad in [
        "shortSummaryText",
        "expand-child",
        "ep1",
        "infobox-above",
        "www.imdb.com",
    ] {
        assert!(match_page(&page(&ARTICLE.replace(bad, "bad")), &fields(), 1, 1).is_none());
    }
}

#[test]
fn uses_explicit_season_number_and_never_confuses_overall_and_season_order() {
    let html = ARTICLE
        .replace("Episodes", "Season_2_(2011)")
        .replace("Earthfall (Pilot)", "Earthfall")
        .replace("Title</th>", "No. in<br>season</th>")
        .replace("id=\"ep1\">1</th>", "id=\"ep7\">7</th><td>1</td>");
    let doc = page(&html);
    assert!(match_page(&doc, &fields(), 2, 1).is_some());
    assert!(match_page(&doc, &fields(), 2, 7).is_none());
    assert!(match_page(&doc, &fields(), 1, 1).is_none());
    for invalid in [
        html.replace("Season_2_(2011)", "Season_2_and_3"),
        html.replace("No. in<br>season", "No. overall"),
        html.replace("id=\"ep7\">7</th>", "id=\"ep1\">1</th>"),
    ] {
        assert!(match_page(&page(&invalid), &fields(), 2, 1).is_none());
    }
}

#[tokio::test]
async fn reads_an_exact_episode_with_permalink_license_and_no_authorization() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let source = Source {
        name: "wikipedia".into(),
        base: format!("http://{}", listener.local_addr().unwrap()),
        cache: None,
        batch: None,
        lang: "en".into(),
        kind: "tv".into(),
        key: String::new(),
    };
    let app = Router::new().route(
        "/w/api.php",
        get(
            |headers: HeaderMap, Query(q): Query<HashMap<String, String>>| async move {
                assert_eq!(q["page"], "Pioneer One");
                assert_eq!(q["prop"], "text|revid");
                assert!(!headers.contains_key("authorization"));
                assert!(
                    headers["user-agent"]
                        .to_str()
                        .unwrap()
                        .contains("github.com/guangl/my-media")
                );
                Json(json!({"parse":page(ARTICLE)}))
            },
        ),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut data = fields();
    source
        .supplement_episode_summary(&mut data, "1", "1")
        .await
        .unwrap();
    assert_eq!(data["episodeSummary"], "A satellite & a test flight.");
    assert_eq!(
        data["_episodeSummarySource"]["url"],
        "https://en.wikipedia.org/w/index.php?oldid=12345#ep1"
    );
    assert_eq!(data["_episodeSummarySource"]["license"], "CC BY-SA 4.0");
    assert!(
        source
            .supplement_episode_summary(&mut data, "1", "1")
            .await
            .is_none()
    );
    server.abort();
}
