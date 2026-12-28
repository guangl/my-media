use super::{Source, matches};
use crate::tests::service;
use serde_json::{Value, json};
use subscription_core::tmdb_hint;
use tempfile::tempdir;

fn source(kind: &str) -> Source {
    Source {
        kind: kind.into(),
        season: "02".into(),
        episode: "03".into(),
        prefix: "1:2:3:4:5:".into(),
        ..Default::default()
    }
}

#[test]
fn matches_works_by_provider_kind_and_season_without_crossing_busy_subscriptions() {
    let temp = tempdir().unwrap();
    let app = service(&temp, true, false);
    let mut state = app.read();
    state["shows"] = json!({
        "a":{"kind":"anime","title":"A","season":2,"bgm":7,"enabled":false},
        "b":{"kind":"series","title":"B","season":2,"ref":"tmdb:42"},
        "c":{"kind":"series","title":"B","season":3,"ref":"tmdb:42"},
        "d":{"kind":"movie","title":"B","ref":"tmdb:42"},
        "e":{"kind":"anime","title":"A","season":2,"bgm":8},
        "f":{"kind":"anime","title":"A [tmdbid=42]","season":2,"bgm":0},
        "g":{"kind":"anime","title":"A","season":2,"bgm":0},
        "h":{"kind":"series","title":" ","season":2},
        "i":{"kind":"other","title":"Other"},
        "":{"kind":"movie","title":"No key"}
    });
    state["jobs"] = json!({"x":{"key":"c","state":"下载中"}});
    app.commit(&state).unwrap();
    let source = json!({"kind":"series","provider":"","external_id":"","season":"02","episode":"03","prefix":"1:2:3:4:5:","tmdb":"42","bangumi":"7"});
    let query = json!({"sources":[source,source]});
    assert!(app.command("previewDelete", &json!({})).is_err());
    let result = app.command("previewDelete", &query).unwrap();
    let rows = result["subscriptions"].as_array().unwrap();
    assert_eq!(
        rows.iter()
            .map(|v| v["label"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "番剧 · A · 第 2 季",
            "电视剧 · B · 第 2 季",
            "番剧 · A [tmdbid=42] · 第 2 季"
        ]
    );
    state["jobs"]["x"]["key"] = json!("a");
    app.commit(&state).unwrap();
    assert_eq!(
        app.command("previewDelete", &query).unwrap()["busy"],
        "番剧 · A · 第 2 季"
    );
    assert_eq!(tmdb_hint("A [tmdbid=42][tmdbid=43]"), None);
    assert_eq!(tmdb_hint("A [tmdbid=0]"), None);
}

#[test]
fn checks_provider_ids_and_separates_movie_and_private_subscriptions() {
    for (kind, provider, id) in [
        ("movie", "wikidata", "Q99"),
        ("av", "av", "TEST-123"),
        ("series", "tvmaze", "8"),
        ("series", "bangumi", "9"),
        ("anime", "bangumi", "9"),
        ("movie", "tmdb", "8"),
    ] {
        let input = Source {
            provider: provider.into(),
            external_id: id.into(),
            ..source(kind)
        };
        let state = json!({"shows":{
            "one":{"kind":if provider=="bangumi"{"anime"}else{kind},"title":"Test","year":2025,
                "ref":format!("{provider}:{id}"),"season":2,"bgm":9},
            "other":{"kind":"movie","title":"Test","ref":"tmdb:99"}
        },"jobs":{}});
        let result = matches(&[input], &state);
        let rows = result["subscriptions"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["key"], "one");
    }
    let invalid = [
        source("bad"),
        Source {
            prefix: String::new(),
            ..source("series")
        },
        Source {
            episode: "0".into(),
            ..source("series")
        },
        source("av"),
        Source {
            provider: "av".into(),
            ..source("av")
        },
        Source {
            provider: "wikidata".into(),
            ..source("movie")
        },
        Source {
            provider: "tmdb".into(),
            ..source("movie")
        },
        Source {
            provider: "bangumi".into(),
            ..source("anime")
        },
    ];
    assert_eq!(matches(&invalid, &json!({}))["subscriptions"], json!([]));
}

#[test]
fn checks_delivery_fingerprint_and_episode_for_unidentified_files() {
    let mut state = json!({"shows":{"s":{"kind":"series","ref":"tvmaze:5","title":"A","season":2}},
        "jobs":{"tag":{"key":"s","kind":"series","path":"p","url":"u","tag":"tag","state":"完成","n":3}},
        "history":{"s":{"3":{"device":1,"path":"p","url":"u","identity":[2,3,4000000005_i64]}}}});
    let count = |state: &Value, kind: &str| {
        matches(&[source(kind)], state)["subscriptions"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(count(&state, "series"), 1);
    state["jobs"]["tag"]["n"] = json!(4);
    assert_eq!(count(&state, "series"), 0);
    state["jobs"]["tag"]["n"] = json!(3);
    state["history"]["s"]["3"]["identity"][0] = json!(9);
    assert_eq!(count(&state, "series"), 0);
    state["history"]["s"]["3"]["identity"][0] = json!(2);
    state["shows"]["s"]["kind"] = json!("movie");
    state["jobs"]["tag"]["kind"] = json!("movie");
    assert_eq!(count(&state, "movie"), 1);
}
