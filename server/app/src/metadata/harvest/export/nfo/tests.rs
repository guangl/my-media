// Adapted for MyMedia from guangl/collect-metadata 4552833 (Apache-2.0).
use super::documents;
use crate::metadata::harvest::export::{OutputFile, OutputOptions};
use serde_json::json;
fn full() -> OutputOptions {
    OutputOptions {
        episodes: true,
        ratings: true,
        synopsis: true,
        credits: true,
        ..Default::default()
    }
}

#[test]
fn writes_compatibility_fields_from_real_values() {
    let record = json!({
        "media_type": "av", "query": "ABC-123",
        "fields": {
            "title": "译名", "title_ja": "原題", "release_date": "2024-04-03",
            "description": "简介", "description_original": "原文 & <>",
            "rating": {"value": 4.1, "scale": 5, "count": 45},
            "official_rating": "R", "custom_rating": "PG", "critic_rating": 92,
            "studio": ["Studio"], "label": "Label", "series": "Title & Series",
            "genres": ["Drama"], "tags": ["Drama"], "cast": ["Actor"], "actresses": ["Actor"],
            "trailer_url": "https://www.youtube.com/watch?v=demo&x=2",
            "official_url": "https://example.com/film"
        }
    });
    let options = full();
    let files = [OutputFile {
        path: "poster.jpg".into(),
        kind: "poster",
        url: String::new(),
        person: None,
    }];
    let docs = documents(&record, &options, &[], &files);
    let nfo = &docs["movie.nfo"];
    for expected in [
        "<title>译名</title>",
        "<sorttitle>ABC-123</sorttitle>",
        "<originaltitle>原題</originaltitle>",
        "<outline>简介</outline>",
        "<originalplot>原文 &amp; &lt;&gt;</originalplot>",
        "<releasedate>2024-04-03</releasedate>",
        "<mpaa>R</mpaa>",
        "<customrating>PG</customrating>",
        "<rating>8.2</rating>",
        "<score>8.2</score>",
        "<votes>45</votes>",
        "<criticrating>92</criticrating>",
        "<maker>Studio</maker>",
        "<publisher>Label</publisher>",
        "<set><name>Title &amp; Series</name></set>",
        "<tag>片商：Studio</tag>",
        "<poster>poster.jpg</poster>",
        "<trailer>https://www.youtube.com/watch?v=demo&amp;x=2</trailer>",
        "<website>https://example.com/film</website>",
    ] {
        assert!(nfo.contains(expected), "{expected} missing from {nfo}");
    }
    assert_eq!(nfo.matches("<actor>").count(), 1);
    assert_eq!(nfo.matches("<tag>Drama</tag>").count(), 1);
    let options =
        serde_json::from_value(json!({"synopsis":false, "ratings":false, "credits":false}))
            .unwrap();
    let docs = documents(&record, &options, &[], &[]);
    for field in [
        "originalplot",
        "outline",
        "criticrating",
        "rating",
        "votes",
        "actor",
    ] {
        assert!(!docs["movie.nfo"].contains(&format!("<{field}>")));
    }
}

#[test]
fn exports_artwork_and_imdb_votes_with_a_safe_video_name() {
    let record = json!({
        "media_type": "movie",
        "query": "Fallback title",
        "fields": {
            "backdrop_url": "https://example.com/fanart.jpg",
            "imdb_rating": {"value": 8.1, "count": 370}
        }
    });
    let paths = ["movie.mkv".to_owned(), "unsafe:name.mkv".to_owned()];
    let docs = documents(&record, &full(), &paths, &[]);
    assert_eq!(docs.len(), 1);
    let xml = &docs["movie.nfo"];
    assert!(xml.contains("<title>Fallback title</title>"));
    assert!(xml.contains("<fanart><thumb>https://example.com/fanart.jpg</thumb></fanart>"));
    assert!(xml.contains("<value>8.1</value><votes>370</votes>"));
}

#[test]
fn exports_bangumi_subject_episodes_only_for_one_numbered_season() {
    let record = json!({
        "media_type": "series",
        "field_sources": {"episodes": "Bangumi"},
        "fields": {
            "title": "动画",
            "bangumi_id": "253",
            "episodes": [{"season": null, "number": 2, "title": "本季第二集"}],
        },
    });
    let mut options = full();
    options.episodes = true;
    let mut paths = vec!["Season 02/S02E02.mkv".to_owned()];
    let docs = documents(&record, &options, &paths, &[]);
    assert!(docs["tvshow.nfo"].contains("<uniqueid type=\"bangumi\">253</uniqueid>"));
    assert!(docs["S02E02.nfo"].contains("<title>本季第二集</title>"));
    assert!(docs["S02E02.nfo"].contains("<season>2</season>"));

    paths.push("Season 01/S01E02.mkv".to_owned());
    let docs = documents(&record, &options, &paths, &[]);
    assert_eq!(docs.len(), 1);
    assert!(docs.contains_key("tvshow.nfo"));
}

#[test]
fn episode_matches_preserve_source_order_and_skip_ambiguous_bangumi_numbers() {
    let mut record = json!({
        "media_type": "series",
        "field_sources": {"episodes": "Bangumi"},
        "fields": {"episodes": [
            {"number": 1, "title": "Subject episode"},
            {"season": 2, "number": 1, "title": "Season episode"},
            {"season": 2, "number": 2, "title": "First"},
            {"season": 2, "number": 2, "title": "Second"},
            {"season": "2", "number": 3, "title": "Invalid season"},
            {"season": null, "number": 3, "title": "Third"},
            {"season": 0, "number": 3, "title": "Special"}
        ]}
    });
    let paths = ["S02E01.mkv", "S02E02.mkv", "S02E03.mkv", "S00E03.mkv"].map(str::to_owned);
    let options = full();
    let docs = documents(&record, &options, &paths, &[]);
    assert!(!docs.contains_key("S02E01.nfo"));
    assert!(!docs.contains_key("S02E02.nfo"));
    assert!(docs["S02E03.nfo"].contains("<title>Third</title>"));
    assert!(docs["S00E03.nfo"].contains("<title>Special</title>"));

    record["field_sources"]["episodes"] = json!("TMDB");
    let docs = documents(&record, &options, &paths, &[]);
    assert!(docs["S02E01.nfo"].contains("<title>Season episode</title>"));
    assert!(docs["S02E02.nfo"].contains("<title>First</title>"));
    assert!(!docs.contains_key("S02E03.nfo"));
}

#[test]
fn exports_special_episodes_and_preserves_xml_and_video_names() {
    let record = json!({"media_type":"series","query":"标题",
        "fields":{"title":"A & B <C>\u{0001}","imdb_id":"tt01","genres":["动画"],
            "cast":["演员"], "writers":["编剧"], "tagline":"标语",
            "episodes":[{"season":0,"number":3,"title":"特别篇","date":"2024-01-01","description":"简介"},
                {"season":1,"number":2,"title":"第二集","file_name":"Series 1x02.mkv"}]}});
    let options = full();
    let paths = [
        "Shows/Series S00E003.mkv",
        "Shows/Series 1x02.mkv",
        "Shows/Series S03E01.mkv",
    ]
    .map(str::to_owned);
    let docs = documents(&record, &options, &paths, &[]);
    assert_eq!(docs.len(), 3);
    assert!(docs["tvshow.nfo"].contains("A &amp; B &lt;C&gt;</title>"));
    assert!(docs["tvshow.nfo"].contains("<name>演员</name>"));
    assert!(docs["tvshow.nfo"].contains("<uniqueid type=\"imdb\">tt01</uniqueid>"));
    assert!(docs["Series S00E003.nfo"].contains("<plot>简介</plot>"));
    assert!(docs["Series 1x02.nfo"].contains("<season>1</season>"));
    assert_eq!(documents(&record, &options, &[], &[]).len(), 2);
}
