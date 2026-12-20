// Adapted for MyMedia from guangl/collect-metadata 4552833 (Apache-2.0).
use super::{asset_url, selected_assets};
use serde_json::json;
#[test]
fn finds_tvmaze_stills_and_portraits_and_excludes_untrusted_images() {
    let record = json!({"fields": {"poster_url":"https://static.tvmaze.com.example.org/a.jpg",
        "episodes":[{"still_url":"https://static.tvmaze.com/one.jpg"}]},
        "sources":[{"provider":"TVmaze","fields":{"cover_url":"https://static.tvmaze.com/poster.jpg"},
            "data":{"gallery":[{"thumbnail_url":"https://static.tvmaze.com/one.jpg"},
                {"full_url":"https://static.tvmaze.com/gallery.jpg"}], "_embedded":{
                "episodeswithspecials":[{"image":{"original":"https://static.tvmaze.com/two.jpg"}}],
                "cast":[{"person":{"name":"演员","image":{"original":"https://static.tvmaze.com/actor.jpg"}}},
                    {"voice":true,"person":{"name":"配音","image":{"medium":"https://static.tvmaze.com/voice.jpg"}}}],
                "crew":[{"type":"Screenplay","person":{"name":"编剧","image":{"original":"https://static.tvmaze.com/writer.jpg"}}},
                    {"type":"Producer","person":{"name":"制片人","image":{"original":"https://static.tvmaze.com/producer.jpg"}}}]}}}]});
    let options = serde_json::from_value(
        json!({"poster":true,"stills":true,"portraits":["actor","voice","writer"]}),
    )
    .unwrap();
    let assets = selected_assets(&record, &options);
    assert_eq!(
        assets
            .iter()
            .map(|item| (item.kind, item.url.path()))
            .collect::<Vec<_>>(),
        [
            ("poster", "/poster.jpg"),
            ("still", "/one.jpg"),
            ("still", "/gallery.jpg"),
            ("still", "/two.jpg"),
            ("actor", "/actor.jpg"),
            ("voice", "/voice.jpg"),
            ("writer", "/writer.jpg"),
        ]
    );
    assert_eq!(assets[5].person.as_deref(), Some("配音"));
    for rejected in [
        "http://static.tvmaze.com/image.jpg",
        "https://static.tvmaze.com:444/image.jpg",
        "https://user@static.tvmaze.com/image.jpg",
        "https://maliciousexampledmm.co.jp/image.jpg",
    ] {
        assert!(asset_url(rejected).is_none());
    }
    assert!(asset_url("https://cdn.dmm.co.jp/image.jpg").is_some());
}
#[test]
fn matches_portable_bangumi_portraits_without_accepting_arbitrary_hosts() {
    let record = json!({"sources":[
        {"provider":"Bangumi","data":{"subject":{"type":2},
            "characters":[{"actors":[
                {"name":"声优","images":{"large":"https://elsewhere.example/voice.jpg","medium":"https://lain.bgm.tv/pic/voice.jpg"}}
            ]}],
            "persons":[
                {"type":1,"name":"导演","relation":"导演","images":{"large":"https://lain.bgm.tv/pic/director.jpg"}},
                {"type":2,"name":"公司","relation":"制作","images":{"large":"https://lain.bgm.tv/pic/company.jpg"}}
            ]
        }},
        {"provider":"Bangumi","data":{"subject":{"type":6},
            "persons":[
                {"type":1,"name":"演员","relation":"主演","images":{"large":"https://lain.bgm.tv/pic/actor.jpg"}},
                {"type":1,"name":"丢弃","relation":"主演","images":{"large":"https://static.tvmaze.com/photo.jpg"}}
            ]
        }}
    ]});
    let options =
        serde_json::from_value(json!({"portraits":["voice","director","actor"]})).unwrap();
    let assets = selected_assets(&record, &options);
    assert_eq!(
        assets
            .iter()
            .map(|asset| (asset.kind, asset.url.host_str(), asset.person.as_deref()))
            .collect::<Vec<_>>(),
        [
            ("voice", Some("lain.bgm.tv"), Some("声优")),
            ("director", Some("lain.bgm.tv"), Some("导演")),
            ("actor", Some("lain.bgm.tv"), Some("演员")),
        ]
    );
}

#[test]
fn classifies_tmdb_aggregate_credits_and_deduplicates_roles() {
    let record = json!({"sources":[{"provider":"TMDB","data":{
        "aggregate_credits":{
            "cast":[
                {"name":"演员","profile_path":"/face.jpg","character":"主角"},
                {"name":"声优","profile_path":"/voice.png","roles":[{"character":"Cat (Voice)"}]},
                {"name":"无效","profile_path":"/nested/path.jpg"}
            ],
            "crew":[{"name":"主创","profile_path":"/crew.png","jobs":[
                {"job":"Series Director"},{"job":"Director"},{"job":"Story"},{"job":"Camera"}
            ]}]
        }
    }}]});
    let options =
        serde_json::from_value(json!({"portraits":["actor","voice","director","writer","crew"]}))
            .unwrap();
    let assets = selected_assets(&record, &options);
    assert_eq!(
        assets.iter().map(|a| a.kind).collect::<Vec<_>>(),
        ["actor", "voice", "director", "writer", "crew"]
    );
    assert_eq!(
        assets[0].url.as_str(),
        "https://image.tmdb.org/t/p/w185/face.jpg"
    );
}
