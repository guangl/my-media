use super::{Metadata, Source, labels, matches};
use serde_json::json;
use std::path::Path;

fn source(metadata: &Metadata) -> Source<'_> {
    Source {
        metadata,
        path: Path::new("/root/A [tmdbid=42]/A.S02E03 [bangumiid=7].mkv"),
        root: Path::new("/root"),
        season: "02",
        episode: "03",
        fingerprint: "1:2:3:4:5:6:7:0",
    }
}

#[test]
fn matches_all_related_subscriptions_once_without_crossing_seasons_or_kinds() {
    let meta = Metadata {
        kind: "series".into(),
        ..Default::default()
    };
    let mut state = json!({"shows":{
        "a":{"kind":"anime","title":"A","season":2,"bgm":7,"enabled":false},
        "b":{"kind":"series","title":"B","season":2,"ref":"tmdb:42"},
        "c":{"kind":"series","title":"B","season":3,"ref":"tmdb:42"},
        "d":{"kind":"movie","title":"B","ref":"tmdb:42"},
        "e":{"kind":"anime","title":"A","season":2,"bgm":8},
        "f":{"kind":"anime","title":"A [tmdbid=42]","season":2,"bgm":0},
        "g":{"kind":"anime","title":"A","season":2,"bgm":0}
    },"jobs":{"x":{"key":"c","state":"下载中"}},"people":{"person":{"ref":"tmdb:42"}}});
    let rows = matches(&[source(&meta), source(&meta)], &state).unwrap();
    assert_eq!(
        labels(&rows),
        [
            "番剧 · A · 第 2 季",
            "电视剧 · B · 第 2 季",
            "番剧 · A [tmdbid=42] · 第 2 季"
        ]
    );
    state["jobs"]["x"]["key"] = json!("a");
    assert!(matches(&[source(&meta)], &state).is_err());
}

#[test]
fn checks_provider_ids_and_separates_movie_and_private_subscriptions() {
    for (kind, provider, id) in [
        ("movie", "wikidata", "Q99"),
        ("av", "av", "TEST-123"),
        ("series", "tvmaze", "8"),
        ("series", "bangumi", "9"),
        ("anime", "bangumi", "9"),
    ] {
        let meta = Metadata {
            kind: kind.into(),
            provider: provider.into(),
            external_id: id.into(),
            ..Default::default()
        };
        let state = json!({"shows":{
            "one":{"kind":if provider=="bangumi" {"anime"} else {kind}, "title":"Test","year":2025,
                "ref":format!("{provider}:{id}"),"season":2,"bgm":9},
            "other":{"kind":"movie","title":"Test","ref":"tmdb:99"}
        },"jobs":{}});
        let rows = matches(&[source(&meta)], &state).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].key, "one");
    }
}

#[test]
fn checks_delivery_fingerprint_and_episode_for_unidentified_files() {
    let meta = Metadata {
        kind: "series".into(),
        ..Default::default()
    };
    let mut state = json!({"shows":{"s":{"kind":"series","ref":"tvmaze:5","title":"A","season":2}},
        "jobs":{"tag":{"key":"s","tag":"tag","state":"完成","n":3}},
        "_deliveries":{"tag":[1,2,3,4000000005_i64]}});
    assert_eq!(matches(&[source(&meta)], &state).unwrap().len(), 1);
    state["jobs"]["tag"]["n"] = json!(4);
    assert!(matches(&[source(&meta)], &state).unwrap().is_empty());
    state["jobs"]["tag"]["n"] = json!(3);
    state["_deliveries"]["tag"][1] = json!(9);
    assert!(matches(&[source(&meta)], &state).unwrap().is_empty());
}
