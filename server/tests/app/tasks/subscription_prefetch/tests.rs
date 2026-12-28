use super::{Library, Report, Track, apply_details, downloads, targets, view, work};
use serde_json::json;
use std::time::Instant;

#[test]
fn numbered_titles_use_any_movie_library_and_exact_id() {
    let libs = [Library {
        id: "lib".into(),
        provider: "auto".into(),
        kind: "movie".into(),
        language: "zh-CN".into(),
        root: "/library".into(),
    }];
    let mut s = json!({"kind":"av","ref":"av:ZZZ-001"});
    assert_eq!(work(&s, &libs).unwrap().id, "ZZZ-001");
    for invalid in [
        "av:../ZZZ-001",
        "av:ZZZ-001.mp4",
        "av:ZZZ-001 ZZZ-002",
        "tmdb:123",
    ] {
        s["ref"] = json!(invalid);
        assert!(work(&s, &libs).is_none());
    }
}
#[test]
fn never_send_raw_provider_urls_or_internal_fields() {
    assert_eq!(
        view(
            &json!({"title":"demo","poster":"https://example.invalid/cover","_machine":{"title":"demo"},"path":"secret"})
        ),
        json!({"title":"demo"})
    );
}

#[test]
fn subtitles_only_follow_active_transfers() {
    for state in [
        "完成",
        "取消",
        "异常",
        "stoppedDL",
        "pausedDL",
        "queuedDL",
        "uploading",
        "等待入库",
        "stalledDL",
    ] {
        let jobs = json!({"a":{"key":"work","state":state,"n":3}});
        assert!(downloads(&jobs).is_empty());
    }
    let active = downloads(&json!({
        "a":{"key":"work","state":"downloading","n":5},
        "b":{"key":"work","state":"forcedDL","n":2},
        "c":{"key":"work","state":"downloading","n":6,"progress":1},
        "d":{"key":"work","state":"downloading"},
        "e":{"key":"other","state":"downloading","n":9}
    }));
    assert_eq!(
        targets("anime", active.get("work"))
            .into_keys()
            .collect::<Vec<_>>(),
        [2, 5]
    );
    assert!(targets("series", None).is_empty());
    assert_eq!(targets("movie", active.get("work")).len(), 1);
    assert!(targets("av", None).is_empty());
}

#[test]
fn compact_snapshot_hides_finished_subtitle_queries_but_keeps_metadata() {
    let due = Instant::now();
    let report = Report {
        identity: String::new(),
        result: json!({"metadata":"已获取"}),
        due,
        tracks: [(
            5,
            Track {
                tag: "a".into(),
                status: "查询中",
                due,
            },
        )]
        .into(),
    };
    let active = downloads(&json!({"a":{"key":"work","state":"downloading"}}));
    assert_eq!(report.visible(active.get("work"))["episode"], 5);
    assert_eq!(report.visible(None), json!({"metadata":"已获取"}));
}

#[test]
fn private_credit_classification_keeps_unverified_cast_unknown() {
    let solo = view(&json!({"performerCount":1, "date":"2099/01/26"}));
    assert_eq!(solo["solo"], true);
    assert_eq!(solo["date"], "2099-01-26");
    assert_eq!(solo["upcoming"], true);
    assert_eq!(view(&json!({"performerCount":14}))["solo"], false);
    assert_eq!(
        view(&json!({"performerCount":1,"tags":"総集編"}))["solo"],
        false
    );
    let partial = view(&json!({"actors":"甲","date":"2026-02-30"}));
    assert!(partial.get("solo").is_none() && partial.get("upcoming").is_none());
}

#[test]
fn search_retains_identity_and_only_adds_compatible_public_details() {
    let fields = json!({"date":"2026-01-22","summary":"剧情","_credits":[1],"_movieLinks":{"tmdb":"123"},
        "poster":format!("/images/posters/{}-1440-q90-v1.webp","a".repeat(64)),
        "_preview":"https://image.tmdb.org/t/p/w342/test.jpg"});
    let mut row = json!({"year":2013,"ref":"wikidata:Q1","image":""});
    apply_details(&mut row, &fields);
    assert!(row.get("details").is_none());
    row["year"] = json!(2026);
    apply_details(&mut row, &fields);
    assert_eq!(row["ref"], "wikidata:Q1");
    assert_eq!(row["image"], fields["_preview"]);
    assert_eq!(row["details"], view(&fields));
    assert!(row["details"].get("_credits").is_none());
    assert!(row["details"].get("_movieLinks").is_none());
}

#[test]
fn series_discovery_preserves_source_identity_for_downloads() {
    let mut row = json!({"kind":"series","ref":"tvmaze:42","title":"99.9","year":2016,"image":"https://static.tvmaze.com/image.jpg"});
    super::apply_details(
        &mut row,
        &json!({"title":"中文剧名","date":"2016-04-17","_titleLocale":"zh-CN","poster":format!("/images/posters/{}-1440-q90-v1.webp","a".repeat(64))}),
    );
    assert_eq!(row["title"], "中文剧名");
    assert_eq!(row["image"], "https://static.tvmaze.com/image.jpg");
    assert_eq!(row["originalTitle"], "99.9");
    assert_eq!(row["ref"], "tvmaze:42");
    super::apply_details(
        &mut row,
        &json!({"title":"另一部","date":"2019-04-17","_titleLocale":"zh-CN"}),
    );
    assert_eq!(row["title"], "中文剧名");
}

#[test]
fn anime_without_bangumi_id_requires_an_unambiguous_import_tag() {
    let libs = [Library {
        id: "lib".into(),
        provider: "auto".into(),
        kind: "anime".into(),
        language: "zh-CN".into(),
        root: "/anime".into(),
    }];
    let mut show = json!({"kind":"anime","title":"Anime [tmdbid=42]","bgm":0,"season":2});
    let request = work(&show, &libs).unwrap();
    assert_eq!(
        (
            request.provider.as_str(),
            request.id.as_str(),
            request.season
        ),
        ("tmdb", "42", 2)
    );
    show["title"] = json!("Anime [tmdbid=42][tmdbid=43]");
    assert!(work(&show, &libs).is_none());
}
