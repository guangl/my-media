use super::{build, code, insert, migrate, name, normalize_feeds, validate};
use serde_json::{Value, json};

fn anime(title: &str, bgm: i64) -> Value {
    build(
        &json!({"title":title,"kind":"anime","bgm":bgm}),
        false,
        false,
    )
    .unwrap()
}

#[test]
fn normalizes_codes_and_rejects_media_labels_or_impossible_dates() {
    for (raw, expected) in [
        ("ｆｃ２  12345", "FC2-PPV-12345"),
        ("TOKYO HOT n_1234", "N1234"),
        ("heydouga-1234-567", "HEYDOUGA-1234-567"),
        ("CARIBBEANCOM.123123-01", "CARIB-123123-01"),
        ("my wife_2024", "MYWIFE-2024"),
        ("DEMO-2041", "DEMO-2041"),
    ] {
        assert_eq!(code(raw).unwrap(), expected)
    }
    for raw in [
        "HEYDOUGA-123456-123",
        "HEYDOUGA-1234-12",
        "CARIB-1234-123",
        "CARIB-123123-12345",
        "CARIB-130123-01",
        "CARIB-123223-01",
        "HEVC-265",
        "ABC-2020",
        "ABC-1234567",
        &"A".repeat(97),
    ] {
        assert!(code(raw).is_err(), "{raw}");
    }
}

#[test]
fn normalizes_seasons_filenames_and_feeds_without_overwriting_other_origins() {
    let mut invalid = anime("Original", 1);
    invalid["title"] = json!("unsafe/title");
    assert!(validate(&invalid).is_err());
    let mut st = json!({"shows":{"old":{"title":"Example","kind":"movie","season":1,"year":2020,"ref":"tmdb:1"}}});
    for year in [2020, 2022] {
        let v = json!({"title":"Example","kind":"movie","season":1,"year":year,"ref":"tmdb:2"});
        assert_eq!(insert(&mut st, "", v).is_ok(), year == 2022);
    }
    for (title, season) in [("第 三 季", 3), ("第7季", 7), ("A Season 12", 12)] {
        assert_eq!(anime(title, 1)["season"], season)
    }
    assert_eq!(name(&json!({"kind":"anime","title":"(2024)"})), "(2024)");
    assert_eq!(name(&json!({"title":"A/\tB","year":2023})), "");
    assert_eq!(name(&json!({"title":"..\\?"})), "");
    for url in [
        "http://example.org",
        "https://user@host",
        "https://:pass@host",
        "https://",
    ] {
        assert!(normalize_feeds(&mut json!({"feeds":[{"url":url}]})).is_err())
    }
    for url in [
        "https://example.org/feed",
        "https://anibt.net/rss/a",
        "https://anibt.net/rss/anime.xml?bgmId=x&groupId=23",
    ] {
        let mut row = json!({"feeds":[{"url":url,"offset":-1}]});
        let old = row.clone();
        normalize_feeds(&mut row).unwrap();
        assert_eq!(row, old);
    }
    assert!(
        normalize_feeds(&mut json!({"feeds":[{"url":"https://example.org","offset":1.5}]}))
            .is_err()
    );
}

#[test]
fn validates_backup_fields_and_private_catalogue() {
    let original = anime("A", 1);
    for (field, bad) in [
        ("title", json!(" A")),
        ("title", json!(".hidden")),
        ("title", json!("A\nB")),
        ("title", json!("A/B")),
        ("title", json!("")),
        ("season", json!(0)),
        ("total", json!(-1)),
        ("enabled", json!(1)),
        ("skip", json!(false)),
        ("day", json!(8)),
        ("start", json!(0)),
        ("end", json!(-1)),
        ("wait", json!(721)),
        ("ceiling", json!(4321)),
        ("limit", json!(-1)),
        ("include", json!(["["])),
        ("exclude", json!([4])),
        ("prefer", Value::Null),
    ] {
        let mut v = original.clone();
        v[field] = bad;
        assert!(validate(&v).is_err(), "{field}");
    }
    let mut oversized = original.clone();
    oversized["title"] = json!("剧".repeat(86));
    assert!(validate(&oversized).is_err());
    assert!(build(&oversized, true, false).is_err());
    let legal = "剧".repeat(83);
    oversized["title"] = json!(format!("{legal} (2025) [tmdbid=42]"));
    validate(&oversized).unwrap();
    assert_eq!(name(&build(&oversized, true, false).unwrap()), legal);
    assert!(build(&json!({"kind":"anime","bgm":0}), false, false).is_err());
    assert!(build(&json!({"bgm":1}), false, false).is_err());
    assert!(
        build(
            &json!({"kind":"anime","bgm":2,"day":"1","title":"A"}),
            false,
            false
        )
        .is_err()
    );
    let movie = json!({"kind":"movie","ref":"tmdb:1","title":"Demo","year":2025,"image":"https://image.tmdb.org/t/p/w342/x.jpg"});
    let good = build(&movie, true, false).unwrap();
    assert_eq!(good["image"], movie["image"]);
    for (field, bad) in [
        ("title", json!("?")),
        ("title", json!("中".repeat(65))),
        ("skip", json!([0])),
        ("skip", json!([1, 5001])),
        ("year", json!(10)),
        ("ref", json!("tmdb:0")),
        ("kind", json!("unknown")),
    ] {
        let mut v = good.clone();
        v[field] = bad;
        assert!(validate(&v).is_err());
    }
    assert!(
        build(
            &json!({"kind":"series","title":"A","ref":"wrong"}),
            false,
            false
        )
        .is_err()
    );
    let mut av =
        json!({"kind":"av","title":"demo-002","ref":"av:DEMO-002","releaseDate":"2024-02-29"});
    assert!(build(&av, false, false).is_err());
    assert_eq!(
        build(&av, false, true).unwrap()["releaseDate"],
        av["releaseDate"]
    );
    av["ref"] = json!("av:DEMO-001");
    assert!(build(&av, false, true).is_err());
}

#[test]
fn migrates_legacy_filters_and_episode_offsets_once() {
    let mut import = json!({"title":"A","enable":true,"weekLabel":"星期三","url":"https://example.org/rss","bgmUrl":"https://bgm.tv/subject/72","globalExclude":true,"exclude":["x"],"downloadNew":true,"currentEpisodeNumber":6,"match":["{{group}}:sub"]});
    let v = migrate(&import, &json!(["x", "y"]), false).unwrap();
    assert_eq!(v["exclude"], json!(["x", "y"]));
    assert_eq!(
        (&v["day"], &v["start"], &v["bgm"]),
        (&json!(3), &json!(7), &json!(72))
    );
    assert_eq!(migrate(&v, &Value::Null, false).unwrap(), v);
    import["downloadNew"] = json!(false);
    let default = migrate(&import, &Value::Null, false).unwrap();
    assert_eq!(default["start"], 1);
    assert!(default["exclude"].as_array().unwrap().len() > 1);
    import["globalExclude"] = json!(false);
    assert_eq!(
        migrate(&import, &Value::Null, false).unwrap()["exclude"],
        json!(["x"])
    );
}

#[test]
fn protects_active_jobs_history_and_unique_keys_during_edits() {
    let mut st = json!({"shows":{},"status":{},"seen":{}});
    let a = anime("A", 1);
    let b = anime("B", 2);
    assert!(insert(&mut st, "absent", a.clone()).is_err());
    let k = insert(&mut st, "", a.clone()).unwrap();
    assert!(insert(&mut st, "", a.clone()).is_err());
    assert!(insert(&mut st, "", anime("a", 3)).is_err());
    let second = insert(&mut st, "", b.clone()).unwrap();
    let mut edit = a.clone();
    edit["bgm"] = json!(0);
    edit["title"] = json!("C");
    assert!(insert(&mut st, "", edit.clone()).is_ok());
    assert!(insert(&mut st, &second, edit).is_err());
    st["jobs"] = json!({"j":{"key":k,"n":3}});
    assert!(insert(&mut st, &k, b.clone()).is_err());
    st["jobs"] = json!({});
    st["history"][&k] = json!({});
    assert!(insert(&mut st, &k, b).is_err());
    assert_eq!(insert(&mut st, &k, a.clone()).unwrap(), k);
    assert_eq!(st["status"][&k]["finished"], false);
    st["history"] = json!({});
    let mut next = a.clone();
    next["season"] = json!(2);
    insert(&mut st, &k, next).unwrap();
    assert!(st["status"][&k].is_null());
    let movie = json!({"kind":"movie","title":"Demo","ref":"tmdb:1","season":1});
    let m = insert(&mut st, "", movie.clone()).unwrap();
    assert!(insert(&mut st, &k, movie.clone()).is_err());
    assert!(insert(&mut st, &m, a).is_err());
    let mut duplicate = movie;
    duplicate["title"] = json!("Other");
    assert!(insert(&mut st, "", duplicate.clone()).is_err());
    duplicate["ref"] = json!("tmdb:2");
    assert!(insert(&mut st, "", duplicate).is_ok());
}

#[test]
fn ignores_unrecognized_fields_in_imports() {
    let mut row = anime("Demo", 3);
    row["_secret"] = json!(true);
    assert!(build(&row, true, false).unwrap().get("_secret").is_none());
}

#[test]
fn only_new_season_subscriptions_drop_the_repeated_suffix() {
    for (raw, title, season) in [
        ("夏日 第二季", "夏日", 2),
        ("夏日第三季", "夏日", 3),
        ("Summer Season 12", "Summer", 12),
        ("夏日 第三季 第2部分", "夏日 第三季 第2部分", 3),
        ("夏日 第二季 外传", "夏日 第二季 外传", 2),
    ] {
        let mut item = anime(raw, 1);
        assert_eq!(item["season"], season);
        assert_eq!(item["title"], title);
        item["title"] = json!(raw);
        assert_eq!(build(&item, true, false).unwrap()["title"], raw);
    }
    let invalid = json!({"kind":"anime","title":".. 第二季","bgm":1});
    assert_eq!(build(&invalid, false, false), Err("无效的订阅"));
}
