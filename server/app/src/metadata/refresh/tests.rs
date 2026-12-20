use super::{combine, merge, refresh_days, thumbnail::original_url};
use chrono::NaiveDate;
use serde_json::json;

#[test]
fn refresh_schedule_and_locks() {
    let today = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    let mut f = json!({"title":"自定","summary":"简介","status":"Ended","ended":"2026-11-14"});
    assert_eq!(refresh_days(&f, 0, today), 30);
    f["ended"] = json!("2026-11-15");
    assert_eq!(refresh_days(&f, 0, today), 7);
    f["status"] = json!("Returning Series");
    assert_eq!(refresh_days(&f, 0, today), 1);
    assert_eq!(refresh_days(&json!({}), 0, today), 1);
    assert_eq!(refresh_days(&f, 11, today), 11);
    merge(
        &mut f,
        &json!({"summary":"","title":"新值","rating":8.9}),
        &["title".into()],
        true,
    );
    assert_eq!(f["title"], "自定");
    assert_eq!(f["summary"], "简介");
    assert_eq!(f["rating"], "8.9");
}

#[test]
fn combines_independent_fields_only_for_consistent_works() {
    let mut fields = json!({"title":"标题","voices":"声优","imdb":"tt1","date":"2025-03-01"});
    assert!(combine(
        &mut fields,
        &json!({"title":"其他","voices":"配音","summary":"简介"}),
        "bangumi"
    ));
    assert_eq!(fields["title"], "标题");
    assert_eq!(fields["voices"], "配音");
    assert_eq!(fields["summary"], "简介");
    assert!(!combine(
        &mut fields,
        &json!({"imdb":"tt2","poster":"错误"}),
        "tvmaze"
    ));
    assert!(!combine(
        &mut fields,
        &json!({"date":"2026-03-01","poster":"错误"}),
        "tmdb"
    ));
    assert!(fields.get("poster").is_none());
}

#[test]
fn conflicting_episode_dates_do_not_mix_synopses() {
    let mut fields = json!({"episodeAirDate":"2020-01-01"});
    assert!(combine(
        &mut fields,
        &json!({"episodeAirDate":"2021-01-01","episodeSummary":"错误","actors":"演员"}),
        "tvmaze"
    ));
    assert_eq!(fields["episodeAirDate"], "2020-01-01");
    assert!(fields.get("episodeSummary").is_none());
    assert_eq!(fields["actors"], "演员");
}

#[test]
fn prefers_original_poster_urls_on_known_hosts_only() {
    for (source, expected) in [
        (
            "https://image.tmdb.org/t/p/w500/a.jpg",
            "https://image.tmdb.org/t/p/original/a.jpg",
        ),
        (
            "https://lain.bgm.tv/r/400/pic/cover/l/12/a.jpg",
            "https://lain.bgm.tv/pic/cover/l/12/a.jpg",
        ),
        (
            "https://static.tvmaze.com/uploads/images/medium_portrait/1/a.jpg",
            "https://static.tvmaze.com/uploads/images/original_untouched/1/a.jpg",
        ),
    ] {
        assert_eq!(original_url(source).as_deref(), Some(expected));
    }
    for bad in [
        "https://other.test/t/p/w500/a.jpg",
        "https://image.tmdb.org@other.test/t/p/w500/a.jpg",
        "http://image.tmdb.org/t/p/w500/a.jpg",
        "https://lain.bgm.tv/arbitrary",
    ] {
        assert!(original_url(bad).is_none());
    }
}
