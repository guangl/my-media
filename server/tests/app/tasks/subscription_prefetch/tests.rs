use super::{
    Library, REPORTS, Report, Track, annotate, apply_details, enrich, for_download, libraries, run,
    show_details, view, work,
};
use crate::{
    infrastructure::db,
    library::prefetch::{cache, enabled},
};
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use metadata_providers::refresh::preparation_key;
use serde_json::json;
use std::{env, fs, time::Instant};
use subscription_core::{downloads, targets};
use tempfile::tempdir;
use uuid::Uuid;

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

#[tokio::test]
#[ignore = "requires a disposable mymedia_test database, temporary MYMEDIA_DATA_DIR and MYMEDIA_SUBSCRIPTION_PREFETCH=1"]
async fn prefetch_respects_library_availability_and_download_identity() {
    let url = env::var("MYMEDIA_TEST_DATABASE_URL").unwrap();
    assert!(url.rsplit('/').next().unwrap().starts_with("mymedia_test"));
    assert!(env::var_os("MYMEDIA_DATA_DIR").is_some() && enabled());
    let pool = db::pool(url);
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.to_str().unwrap();
    let library = Uuid::new_v4().to_string();
    let mut conn = db::connection(&pool).await.unwrap();
    sql_query(
        "INSERT INTO mymedia.library(id,name,kind,language,provider,roots)
        VALUES ($1::uuid,$1::text,'movie','zh-CN','auto',ARRAY[$2])",
    )
    .bind::<Text, _>(&library)
    .bind::<Text, _>(path)
    .execute(&mut conn)
    .await
    .unwrap();
    let movie = json!({"kind":"movie","ref":"tmdb:123","enabled":true});
    let config = db::data().join("config/credit-names");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join(format!("{library}.tsv")), "# aduo\n").unwrap();
    assert!(for_download(&pool, &movie).await.is_none());
    fs::write(root.join(".media-subscriptions-root"), b"").unwrap();
    assert_eq!(libraries(&pool).await.len(), 1);
    for (provider, id, fields) in [
        (
            "tmdb",
            "123",
            json!({"title":"夜航","path":"hidden","date":"2025-01-01"}),
        ),
        (
            "av",
            "ZZZ-001",
            json!({"title":"编号","actresses":"光井はる","performerCount":1,"date":"2099-02-01"}),
        ),
    ] {
        let key = preparation_key(&library, "zh-CN", provider, id);
        cache::store(&key, &serde_json::to_vec(&fields).unwrap())
            .await
            .unwrap();
    }
    let data = for_download(&pool, &movie).await.unwrap();
    assert_eq!(data["title"], "夜航");
    assert!(data.get("path").is_none());
    let numbered = json!({"kind":"av","ref":"av:ZZZ-001","enabled":true,"rule":"p"});
    let mut state = json!({
        "kinds":["movie","av"],"live":true,"preview":false,
        "items":[{"id":"m"},{"id":"n"}],
        "shows":{"m":movie,"n":numbered,"skip":{"enabled":false},"invalid":{"enabled":true}},
        "jobs":{"transfer":{"key":"m","state":"downloading","n":1}},
        "_credits":[{},{"rule":"a"},numbered]
    });
    let mut rows = vec![numbered.clone(), movie.clone(), json!({"kind":"series"})];
    enrich(&pool, &mut rows, &state).await;
    assert_eq!(rows[0], numbered);
    assert_eq!(rows[1]["details"]["title"], "夜航");
    assert!(rows[2].get("details").is_none());
    assert_eq!(
        show_details(&pool, &movie, &state).await.unwrap()["title"],
        "夜航"
    );
    assert_eq!(
        show_details(&pool, &numbered, &state).await.unwrap()["solo"],
        true
    );
    assert!(show_details(&pool, &rows[2], &state).await.is_none());
    run(&pool, json!(null)).await;
    run(&pool, state.clone()).await;
    state["_credits"] = json!([numbered]);
    run(&pool, state.clone()).await;
    run(&pool, state.clone()).await;
    let mut result = state.clone();
    annotate(&mut result);
    assert_eq!(result["items"][0]["preparation"]["metadata"], "已获取");
    assert_eq!(result["items"][1]["preparation"]["details"]["solo"], true);
    {
        let reports = REPORTS.lock().unwrap();
        assert_eq!(reports.len(), 2);
        assert_eq!(reports["m"].tracks.len(), 1);
    }
    state["jobs"] = json!({});
    state["shows"]["n"]["enabled"] = json!(false);
    run(&pool, state.clone()).await;
    {
        let reports = REPORTS.lock().unwrap();
        assert_eq!(reports.len(), 1);
        assert!(reports["m"].tracks.is_empty());
    }
    state["preview"] = json!(true);
    run(&pool, state.clone()).await;
    assert!(REPORTS.lock().unwrap().is_empty());
    assert!(show_details(&pool, &movie, &state).await.is_none());
    let mut rows = vec![movie.clone()];
    enrich(&pool, &mut rows, &state).await;
    assert_eq!(rows[0], movie);
    sql_query("UPDATE mymedia.library SET unavailable=roots WHERE id=$1::uuid")
        .bind::<Text, _>(&library)
        .execute(&mut conn)
        .await
        .unwrap();
    assert!(for_download(&pool, &movie).await.is_none());
}
