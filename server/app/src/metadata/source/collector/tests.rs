use super::{
    anibt_series, complete_subject, listed_episode, number, tmdb_episode, tmdb_work, unique_match,
    verified,
};
use crate::metadata::chinese_field;
use crate::metadata::source::Source;
use crate::mymedia::v1::Candidate;
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde_json::json;
use tokio::net::TcpListener;

#[test]
fn uses_regional_text_per_field_and_skips_numbered_titles() {
    let mut ep = json!({"name":"Episode 7","translations":{"translations":[
        {"iso_639_1":"zh","iso_3166_1":"TW","data":{"name":"重逢","overview":"其他"}},
        {"iso_639_1":"zh","iso_3166_1":"CN","data":{"name":"第 ７ 話","overview":"简介"}},
        {"iso_639_1":"ja","data":{"name":"再会"}},
        {"iso_639_1":"en","data":{"name":"Reunion"}}
    ]}});
    let mut fields = json!({"language":"ja"});
    tmdb_episode(&ep, &mut fields, "zh-CN");
    assert_eq!(fields["episodeTitle"], "重逢");
    assert_eq!(fields["episodeSummary"], "简介");
    ep["translations"]["translations"][0]["data"]["name"] = json!("第7集");
    tmdb_episode(&ep, &mut fields, "zh-CN");
    assert_eq!(fields["episodeTitle"], "再会");
    tmdb_episode(&ep, &mut fields, "en-US");
    assert_eq!(fields["episodeTitle"], "Reunion");
    tmdb_episode(&json!({"name":"Episode 7"}), &mut fields, "zh-CN");
    assert_eq!(fields["episodeTitle"], "");
}

#[test]
fn preserves_numeric_movie_titles_and_deduplicates_aliases() {
    let mut fields = json!({"original":"Original"});
    tmdb_work(
        &json!({"title":"1917","alternative_titles":{"titles":[
            {"title":"1917"},{"title":"Original"},{"title":"别名"},{"title":" 别名 "}
        ]}}),
        &mut fields,
        "zh-CN",
        true,
    );
    assert_eq!(fields["title"], "1917");
    assert_eq!(fields["aliases"], "别名");
}

#[test]
fn a_chinese_locale_does_not_make_english_work_text_a_translation() {
    let mut fields = json!({});
    tmdb_work(
        &json!({"translations":{"translations":[
            {"iso_639_1":"zh","iso_3166_1":"CN","data":{"title":"Pioneer One","overview":"An unexpected arrival."}}
        ]}}),
        &mut fields,
        "zh-CN",
        true,
    );
    assert_eq!(fields["title"], "Pioneer One");
    assert!(!chinese_field(&fields, "title"));
    assert!(!chinese_field(&fields, "summary"));
}

#[tokio::test]
async fn tvmaze_work_and_episode_descriptions_are_plain_text_before_translation() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let src = Source {
        cache: None,
        batch: None,
        name: "tvmaze".into(),
        base: format!("http://{}", listener.local_addr().unwrap()),
        key: String::new(),
        lang: "zh-CN".into(),
        kind: "tv".into(),
    };
    let app = Router::new()
        .route("/shows/4908", get(|| async {
            Json(json!({"id":4908,"name":"Pioneer One","summary":"<p>A <b>space</b> drama.</p>"}))
        }))
        .route("/shows/4908/episodebynumber", get(|| async {
            Json(json!({"name":"Arrival","summary":"<p>One &amp; two.</p>"}))
        }));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let fields = src.detail("4908", "1", "1", "").await.unwrap();
    assert_eq!(fields["summary"], "A space drama.");
    assert_eq!(fields["episodeTitle"], "Arrival");
    assert_eq!(fields["episodeSummary"], "One & two.");
    server.abort();
}

#[test]
fn separates_specials_and_fractional_episodes_from_season_numbers() {
    let ep = json!({"ep":3.0,"sort":15});
    assert_eq!(number(&ep, false), Some(3));
    assert_eq!(number(&ep, true), Some(15));
    assert_eq!(number(&json!({"ep":0,"sort":9}), false), Some(9));
    assert_eq!(number(&json!({"ep":3.5,"sort":3}), false), None);
}

#[test]
fn conflicting_dates_veto_even_equal_titles_and_later_seasons_require_dates() {
    let mut fields = json!({"episodeTitle":"重逢"});
    let ep = json!({"name_cn":"重逢","airdate":"2026-03-01"});
    assert!(verified(&fields, &ep, 1));
    assert!(!verified(&fields, &ep, 2));
    fields["episodeAirDate"] = json!("2026-03-02");
    assert!(!verified(&fields, &ep, 1));
    fields["episodeAirDate"] = json!("2026-03-01");
    assert!(verified(&fields, &ep, 2));
    assert!(!verified(
        &json!({"episodeTitle":"第3集"}),
        &json!({"name":"第3集"}),
        1
    ));
}

#[test]
fn matches_scanner_width_without_discarding_significant_punctuation() {
    let mut hits = vec![Candidate {
        title: "超辉夜姬！".into(),
        year: "2026".into(),
        external_id: "1575337".into(),
        ..Default::default()
    }];
    assert_eq!(
        unique_match(&hits, "超辉夜姬!", "2026").as_deref(),
        Some("1575337")
    );
    assert_eq!(unique_match(&hits, "超辉夜姬!", "2013"), None);
    assert_eq!(unique_match(&hits, "超辉夜姬", "2026"), None);
    hits.push(Candidate {
        title: "超辉夜姬!".into(),
        external_id: "2".into(),
        ..hits[0].clone()
    });
    assert_eq!(unique_match(&hits, "超辉夜姬!", "2026"), None);
}

#[test]
fn requires_one_distinct_identity_and_preserves_year_constraints() {
    let candidate = |id: &str, year: &str| Candidate {
        original: "The  Show".into(),
        external_id: id.into(),
        year: year.into(),
        ..Default::default()
    };
    let hits = [
        candidate("7", "2020"),
        candidate("7", "2020"),
        candidate("8", "2021"),
    ];
    assert_eq!(
        unique_match(&hits, "the show", "2020").as_deref(),
        Some("7")
    );
    assert_eq!(unique_match(&hits, "The Show", ""), None);
    assert_eq!(unique_match(&hits, "The Show", "2022"), None);
    assert_eq!(unique_match(&hits, " ", "2020"), None);
}

#[tokio::test]
async fn collects_only_verified_missing_fields_and_rejects_duplicate_numbers() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut src = Source {
        cache: None,
        batch: None,
        name: "bangumi".into(),
        base: format!("http://{}", listener.local_addr().unwrap()),
        key: String::new(),
        lang: "zh-CN".into(),
        kind: "tv".into(),
    };
    let app = Router::new()
        .route("/search/subjects",post(||async {Json(json!({"data":[{"name":"Show","id":42,"type":6},{"name":"Anime","id":43,"type":2}]}))}))
        .route("/subjects/42",get(||async {Json(json!({"id":42,"summary":"简介","rating":{"score":8},"tags":[{"name":"科幻"}]}))}))
        .route("/episodes",get(||async {Json(json!({"data":[
            {"subject_id":42,"type":0,"ep":3,"airdate":"2026-01-01","name_cn":"重逢","desc":"第三集剧情"},
            {"subject_id":43,"type":0,"ep":3},
            {"subject_id":42,"type":1,"sort":3},
            {"ep":4},{"ep":4}
        ]}))}));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    assert_eq!(
        src.resolve("12", "Show", "", false, &mut Vec::new())
            .await
            .unwrap()
            .as_deref(),
        Some("12")
    );
    assert_eq!(
        src.resolve("", "Show", "", false, &mut Vec::new())
            .await
            .unwrap()
            .as_deref(),
        Some("42")
    );
    assert_eq!(
        src.resolve("", "Show", "", true, &mut Vec::new())
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        src.resolve("", "Anime", "", true, &mut Vec::new())
            .await
            .unwrap()
            .as_deref(),
        Some("43")
    );
    let mut fields = json!({"title":"主来源","episodeAirDate":"2026-01-01"});
    src.supplement("42", "2", "3", &mut fields).await.unwrap();
    assert_eq!(
        fields,
        json!({"title":"主来源","episodeAirDate":"2026-01-01","summary":"简介","tags":"科幻",
        "episodeTitle":"重逢","episodeSummary":"第三集剧情","bangumiScore":8,"bangumiVotes":null})
    );
    assert!(src.bangumi_episode("42", 2, 4).await.is_err());
    let mut other = json!({"episodeAirDate":"2026-01-02","summary":"已有简介"});
    src.supplement("42", "2", "3", &mut other).await.unwrap();
    assert_eq!(other["summary"], "已有简介");
    assert!(other.get("episodeTitle").is_none());
    src.lang = "en-US".into();
    let mut english = json!({});
    src.supplement("42", "2", "3", &mut english).await.unwrap();
    assert_eq!(english["bangumiScore"], 8);
    assert!(english.get("summary").is_none());
    src.name = "wikidata".into();
    assert!(
        src.resolve("", "Show", "", false, &mut Vec::new())
            .await
            .unwrap()
            .is_none()
    );
    assert!(src.supplement("42", "2", "3", &mut english).await.is_err());
    server.abort();
}

#[test]
fn trusts_tagged_chinese_with_a_katakana_name_but_not_japanese_fallbacks() {
    let mut fields = json!({"language":"ja"});
    let ep = json!({"translations":{"translations":[
        {"iso_639_1":"zh","iso_3166_1":"CN","data":{"overview":"主角遇到了ポウ。"}},
        {"iso_639_1":"ja","data":{"name":"夏の海"}}
    ]}});
    tmdb_episode(&ep, &mut fields, "zh-CN");
    assert!(chinese_field(&fields, "episodeSummary"));
    assert!(!chinese_field(&fields, "episodeTitle"));
}

#[test]
fn requires_unique_localized_season_entries_before_skipping_episode_requests() {
    let row = json!({"show_id":10,"season_number":2,"episode_number":4,"air_date":"2020-02-03",
        "name":"重逢","overview":"久别重逢","still_path":"/frame.jpg"});
    let season = |r: &serde_json::Value| json!({"season_number":2,"episodes":[r]});
    assert_eq!(
        listed_episode(&season(&row), true, "10", 2, 4),
        Some(row.clone())
    );
    for (key, value) in [
        ("name", json!("第4集")),
        ("overview", json!("見つけた")),
        ("overview", json!("")),
        ("season_number", json!(1)),
        ("episode_number", json!(5)),
        ("show_id", json!(11)),
        ("still_path", json!(null)),
        ("air_date", json!("2020-02-31")),
    ] {
        let mut bad = row.clone();
        bad[key] = value;
        assert_eq!(listed_episode(&season(&bad), true, "10", 2, 4), None);
    }
    let maze = json!({"season":2,"number":4,"name":"One","airdate":"2020-02-03"});
    assert_eq!(
        listed_episode(&json!([maze]), false, "5", 2, 4),
        Some(maze.clone())
    );
    assert_eq!(listed_episode(&json!([maze, maze]), false, "5", 2, 4), None);
}

#[test]
fn japanese_precedes_english_only_after_chinese_episode_fields_are_exhausted() {
    let episode = json!({"name":"Night","overview":"Night sky","translations":{"translations":[
    {"iso_639_1":"zh","iso_3166_1":"CN","data":{"name":"星夜","overview":"夜の空"}},
    {"iso_639_1":"ja","data":{"name":"星の夜","overview":"夜の空"}}
    ]}});
    let mut fields = json!({"language":"ja"});
    tmdb_episode(&episode, &mut fields, "zh-CN");
    assert_eq!(fields["episodeTitle"], "星夜");
    assert_eq!(fields["episodeSummary"], "夜の空");
    let mut chinese = episode;
    chinese["overview"] = json!("他去了白帆之都（ホワイトセイルズ）。");
    tmdb_episode(&chinese, &mut fields, "zh-CN");
    assert_eq!(fields["episodeSummary"], chinese["overview"]);
}

#[test]
fn latin_episode_text_under_chinese_locale_still_needs_localization() {
    let ep = json!({"translations":{"translations":[
        {"iso_639_1":"zh","iso_3166_1":"CN","data":{"name":"Open Your Heart","overview":"AI 的故事"}}
    ]}});
    let mut fields = json!({"language":"ja"});
    tmdb_episode(&ep, &mut fields, "zh-CN");
    assert_eq!(fields["episodeTitle"], "Open Your Heart");
    assert!(!chinese_field(&fields, "episodeTitle"));
    assert!(chinese_field(&fields, "episodeSummary"));
}

#[test]
fn anibt_requires_unique_tv_subject_and_trusted_cover() {
    let row = json!({"bgmId":42,"kind":"TV","title":{"chinese":"作品","japanese":"原名"},"cover":"https://example.org/poster.jpg"});
    let mut data = json!({"ok":true,"data":{"byWeekday":[{"animes":[row]}]}});
    let fields = anibt_series(&data, "42").unwrap();
    assert_eq!(fields["original"], "原名");
    assert_eq!(fields["poster"], "");
    assert!(anibt_series(&data, "43").is_none());
    data["data"]["byWeekday"][0]["animes"] = json!([row, row]);
    assert!(anibt_series(&data, "42").is_none());
}

#[test]
fn fallback_rejects_partial_or_ambiguous_episode_lists() {
    let mut data = json!({"id":42,"type":2,"eps_count":2,"eps":[{"id":10,"sort":1,"type":0},{"id":11,"sort":2,"type":0}]});
    assert_eq!(complete_subject(&data, "42").unwrap().len(), 2);
    assert!(complete_subject(&data, "43").is_none());
    data["eps_count"] = json!(3);
    assert!(complete_subject(&data, "42").is_none());
    data["eps_count"] = json!(2);
    data["eps"][1]["sort"] = json!(1);
    assert!(complete_subject(&data, "42").is_none());
    data["eps"][1] = json!({"id":10,"sort":2,"type":0});
    assert!(complete_subject(&data, "42").is_none());
    data["eps"][1] = json!({"id":11,"sort":2,"type":0,"subject_id":43});
    assert!(complete_subject(&data, "42").is_none());
}

#[tokio::test]
async fn uses_a_complete_bangumi_subject_after_an_outage_only_for_regular_episodes() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let source = Source {
        name: "bangumi".into(),
        base: format!("http://{}/v0", listener.local_addr().unwrap()),
        lang: "zh-CN".into(),
        kind: "tv".into(),
        key: "fixture".into(),
        batch: None,
        cache: None,
    };
    let app = Router::new()
        .route(
            "/v0/episodes",
            get(|headers: HeaderMap| async move {
                assert_eq!(headers["authorization"], "Bearer fixture");
                StatusCode::BAD_GATEWAY
            }),
        )
        .route(
            "/subject/42",
            get(|headers: HeaderMap| async move {
                assert!(!headers.contains_key("authorization"));
                Json(json!({"id":42,"type":2,"eps_count":2,"eps":[
                    {"id":10,"sort":1,"type":0},{"id":11,"sort":2,"type":0,"subject_id":42}
                ]}))
            }),
        );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut entries = Vec::new();
    source
        .visit_episodes("42", false, |n, ep| {
            entries.push((n, ep["id"].as_u64().unwrap()));
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(entries, [(1, 10), (2, 11)]);
    assert!(
        source
            .visit_episodes("42", true, |_, _| panic!(
                "specials are not interchangeable"
            ))
            .await
            .is_err()
    );
    server.abort();
}
