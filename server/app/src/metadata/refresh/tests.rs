use super::{combine, merge, refresh_days, thumbnail::original_url, tmdb_hint};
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
        "zh-CN",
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
        "bangumi",
        "zh-CN",
        false
    ));
    assert_eq!(fields["title"], "标题");
    assert_eq!(fields["voices"], "配音");
    assert_eq!(fields["summary"], "简介");
    assert!(!combine(
        &mut fields,
        &json!({"imdb":"tt2","poster":"错误"}),
        "tvmaze",
        "zh-CN",
        false
    ));
    assert!(!combine(
        &mut fields,
        &json!({"date":"2026-03-01","poster":"错误"}),
        "tmdb",
        "zh-CN",
        false
    ));
    assert!(fields.get("poster").is_none());
}

#[test]
fn conflicting_episode_dates_do_not_mix_synopses() {
    let mut fields = json!({"episodeAirDate":"2020-01-01"});
    assert!(combine(
        &mut fields,
        &json!({"episodeAirDate":"2021-01-01","episodeSummary":"错误","actors":"演员"}),
        "tvmaze",
        "zh-CN",
        false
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

#[test]
fn chinese_episode_text_beats_original_only_for_verified_broadcast_offsets() {
    let primary = json!({"original":"同じ作品","date":"2022-10-15","episodeAirDate":"2022-10-22",
        "episodeTitle":"文化节","episodeSummary":"千代さんが三徹して"});
    let mut other = json!({"original":"同じ作品","date":"2022-10-16","episodeAirDate":"2022-10-23",
        "episodeTitle":"文化祭","episodeSummary":"・千代熬了三个通宵","still":"wrong"});
    let mut combined = primary.clone();
    assert!(combine(&mut combined, &other, "tmdb", "zh-CN", true));
    assert_eq!(combined["episodeSummary"], other["episodeSummary"]);
    assert_eq!(combined["episodeTitle"], primary["episodeTitle"]);
    assert!(combined.get("still").is_none());
    let mut stored = primary.clone();
    merge(
        &mut stored,
        &combined,
        &["episodeSummary".into()],
        false,
        "zh-CN",
    );
    assert_eq!(stored, primary);
    merge(&mut stored, &combined, &[], false, "zh-CN");
    assert_eq!(stored, combined);
    merge(&mut stored, &primary, &[], true, "zh-CN");
    assert_eq!(stored, combined);
    for (lang, shift) in [("ja-JP", true), ("zh-CN", false)] {
        let mut fields = primary.clone();
        combine(&mut fields, &other, "tmdb", lang, shift);
        assert_eq!(fields, primary);
    }
    other["original"] = json!("別の作品");
    let mut fields = primary.clone();
    combine(&mut fields, &other, "tmdb", "zh-CN", true);
    assert_eq!(fields, primary);
    other["episodeAirDate"] = primary["episodeAirDate"].clone();
    combine(&mut fields, &other, "tmdb", "zh-CN", false);
    assert_eq!(fields["episodeSummary"], other["episodeSummary"]);
}

#[test]
fn only_use_unambiguous_tmdb_tags_below_library_root() {
    assert_eq!(
        tmdb_hint("/tv/Show [tmdbid=93256]/Season 1/E01.mkv", "/tv"),
        Some("93256")
    );
    assert_eq!(
        tmdb_hint("/movies/[TMDBID=42]/a [tmdbid=42].mp4", "/movies"),
        Some("42")
    );
    assert_eq!(tmdb_hint("/tv/[tmdbid=1]/[tmdbid=2]", "/tv"), None);
    assert_eq!(tmdb_hint("/tv/[tmdbid=0]", "/tv"), None);
    assert_eq!(tmdb_hint("/tv/[tmdbid=1]/a", "/tv/[tmdbid=1]"), None);
    assert_eq!(tmdb_hint("/tv2/[tmdbid=1]", "/tv"), None);
}

#[test]
fn aligns_unpadded_episode_dates_without_accepting_invalid_dates() {
    for (a, b, matched) in [
        ("2011-1-8", "2011-01-08", true),
        ("2011-01-08", "2011-1-8", true),
        ("2011-1-8", "2011-01-09", false),
        ("2011-02-30", "2011-02-30", false),
    ] {
        let mut primary = json!({"episodeAirDate":a});
        let other = json!({"episodeAirDate":b,"episodeSummary":"分集简介"});
        combine(&mut primary, &other, "tmdb", "zh-CN", false);
        assert_eq!(primary.get("episodeSummary").is_some(), matched);
    }
}
