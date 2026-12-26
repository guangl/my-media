use super::mapping::{clear_previous_episode, enrich, lookup, parse, sidecar};
use super::{
    Job, bangumi_hint,
    policy::{combine, episode_interval, merge, refresh_days},
    thumbnail::original_url,
    tmdb_hint,
    translation::{library_enabled, translation_inputs},
};
use chrono::NaiveDate;
use serde_json::json;

#[test]
fn complete_episodes_override_daily_rechecks_without_bangumi_id() {
    let fields = json!({"episodeTitle":"第一集","episodeSummary":"剧情","still":"local.jpg"});
    assert_eq!(episode_interval(&fields, 0, 1), 365);
    assert_eq!(episode_interval(&fields, 14, 1), 14);
    for key in ["episodeTitle", "episodeSummary", "still"] {
        let mut incomplete = fields.clone();
        incomplete[key] = json!("  ");
        assert_eq!(episode_interval(&incomplete, 0, 7), 7);
    }
}

#[test]
fn japanese_fallback_needs_translation_even_with_a_still_and_a_chinese_locale_tag() {
    let source = json!({"episodeTitle":"仲間ができた", "episodeSummary":"村を守る",
        "still":"local.jpg","_episodeFallback":"ja","_zh":{"episodeTitle":true}});
    assert_eq!(episode_interval(&source, 0, 1), 1);
    assert_eq!(episode_interval(&source, 0, 30), 7);
    assert_eq!(episode_interval(&source, 14, 1), 14);
    let texts = translation_inputs(&source, &source, &["episodeSummary".into()], "zh-CN");
    assert_eq!(json!(texts), json!({"episodeTitle":"仲間ができた"}));
}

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

#[test]
fn episode_links_require_unambiguous_local_keys_and_valid_dates() {
    let mut link = json!({"library_id":"anime","tmdb":10,"season":2,"episode":13,"tmdb_season":0,"tmdb_episode":1,"bangumi":55,"bangumi_episode":1234,"air":"2023-03-29"});
    let read = |rows: serde_json::Value| parse(rows.to_string().as_bytes());
    assert!(
        read(json!([link]))
            .unwrap()
            .contains_key(&("anime".into(), 10, 2, 13))
    );
    let original = link.clone();
    let mut reviewed = link.clone();
    reviewed["bangumi_air"] = json!("2023-04-25");
    assert!(read(json!([reviewed])).is_some());
    reviewed["bangumi_air"] = json!("2023-04-31");
    assert!(read(json!([reviewed])).is_none());
    link["tmdb_episode"] = json!(2);
    assert!(read(json!([original, link])).is_none());
    link["library_id"] = json!("other");
    assert_eq!(read(json!([original, link])).unwrap().len(), 2);
    link["air"] = json!("2023-02-29");
    assert!(read(json!([link])).is_none());
}

#[test]
fn remapping_respects_manual_fields_and_drops_unrelated_episode_text() {
    let mut fields =
        json!({"title":"系列","episodeTitle":"人工标题","episodeSummary":"第一季","bangumiId":"1"});
    clear_previous_episode(&mut fields, &["episodeTitle".into()]);
    assert_eq!(fields["title"], "系列");
    assert_eq!(fields["episodeTitle"], "人工标题");
    assert!(fields["episodeSummary"].is_null() && fields["bangumiId"].is_null());
}
#[test]
fn requires_one_episode_tvdb_id() {
    let id = r#"<uniqueid type="tvdb">123</uniqueid>"#;
    assert_eq!(
        sidecar(&format!("<episodedetails>{id}</episodedetails>")),
        Some(123)
    );
    assert_eq!(
        sidecar(&format!("<episodedetails>{id}{id}</episodedetails>")),
        None
    );
    assert_eq!(sidecar(&format!("<tvshow>{id}</tvshow>")), None);
    let mut fields = json!({"episodeTitle":"中文标题"});
    merge(
        &mut fields,
        &json!({"episodeTitle":"スタート","_zh":{"episodeTitle":true}}),
        &[],
        true,
        "zh-CN",
    );
    assert_eq!(fields["episodeTitle"], "中文标题");
}

#[test]
fn prefers_chinese_across_sources_and_preserves_original_episode_names() {
    let mut f = json!({"episodeTitle":"星の夜","episodeSummary":"夜空下的约定"});
    enrich(
        &mut f,
        &json!({"name_cn":"星夜","name":"星の夜","desc":"彼らの約束"}),
        7,
        "zh-CN",
    );
    assert_eq!(f["episodeTitle"], "星夜");
    assert_eq!(f["episodeSummary"], "夜空下的约定");
    let mut empty = json!({});
    enrich(
        &mut empty,
        &json!({"name":"第13話","desc":"空を見上げる"}),
        7,
        "zh-CN",
    );
    assert_eq!(empty["episodeTitle"], "第13話");
    assert_eq!(empty["episodeSummary"], "空を見上げる");
    merge(
        &mut empty,
        &json!({"episodeTitle":"星空","episodeSummary":"仰望天空"}),
        &[],
        false,
        "zh-CN",
    );
    assert_eq!(empty["episodeTitle"], "星空");
    assert_eq!(empty["episodeSummary"], "仰望天空");
    merge(
        &mut empty,
        &json!({"episodeTitle":"第13話","episodeSummary":"空を見上げる"}),
        &[],
        true,
        "zh-CN",
    );
    assert_eq!(empty["episodeTitle"], "星空");
    assert_eq!(empty["episodeSummary"], "仰望天空");
}

#[test]
fn translates_only_unlocked_fallback_and_prefers_later_official_text() {
    let new = json!({"title":"Film","summary":"Original", "episodeTitle":"第2集","episodeSummary":"Other"});
    let mut old = new.clone();
    old["episodeSummary"] = json!("人工修改");
    let texts = translation_inputs(&old, &new, &["title".into()], "zh-CN");
    assert_eq!(json!(texts), json!({"summary":"Original"}));
    let mut old =
        json!({"title":"译名","summary":"机翻","_machine":{"title":"译名","summary":"机翻"}});
    let source = json!({"title":"官方名","summary":"官方简介"});
    merge(&mut old, &source, &["title".into()], false, "zh-CN");
    assert_eq!(old["summary"], "官方简介");
    assert_eq!(old["title"], "译名");
    assert_eq!(old["_machine"], json!({"title":"译名"}));
    assert!(translation_inputs(&source, &source, &[], "zh-CN").is_empty());
}

#[test]
fn explicit_library_selection_can_restrict_or_disable_automation() {
    assert!(library_enabled("*", "a"));
    assert!(library_enabled("b, a", "a"));
    assert!(!library_enabled("b,c", "a"));
    assert!(!library_enabled("", "a"));
    assert!(!library_enabled("0", "a"));
}

#[test]
fn localizes_descriptions_and_lists_for_the_library_locale() {
    let source = json!({"title":"蓝色星球","summary":"海洋","original":"青い星","genres":"自然","actors":"张三","language":"ja","seasonTitle":"海洋篇","episodeTitle":"第2集","rating":"8","status":"已完结"});
    let texts = translation_inputs(&source, &source, &["summary".into()], "en-US");
    assert_eq!(
        json!(texts),
        json!({"title":"蓝色星球","genres":"自然","actors":"张三","seasonTitle":"海洋篇","episodeTitle":"第2集","status":"已完结"})
    );
    let mut cached = json!({"title":"Blue Planet","_machine":{"title":"Blue Planet"},"_machineSource":{"title":"蓝色星球"},"_machineTarget":{"title":"en-US"}});
    merge(&mut cached, &source, &[], false, "en-US");
    assert_eq!(cached["title"], "Blue Planet");
    assert!(!translation_inputs(&cached, &source, &[], "en-US").contains_key("title"));
    merge(
        &mut cached,
        &json!({"title":"The Blue Planet"}),
        &[],
        false,
        "en-US",
    );
    assert_eq!(cached["title"], "The Blue Planet");
}

#[test]
fn reviewed_episode_rejects_changed_targets_and_preserves_manual_choices() {
    let target = json!({"type":"tv","id":10,"season":0,"episode":1});
    let identity = json!({"targets":[target],"verified":target,"air":"2020-02-03",
                          "bangumi":42,"bangumi_episode":555});
    let mut job: Job = serde_json::from_value(json!({
        "id":"item","claim":"claim","library_id":"anime","queued_ms":0,"revision":1,
        "path":"/media/Show/S02E13.mp4","root":"/media","fingerprint":"test",
        "kind":"anime","language":"zh-CN","series":"Show","year":"2020",
        "season":"2","episode":"13","fields":{"_tmdbHint":"10"},"locked":[],
        "provider":"tmdb","automatic":true,"external_id":"10","force_refresh":false,
        "days":1,"thumbnail":"","identification":identity
    }))
    .unwrap();
    assert_eq!(
        lookup(&job).unwrap().unwrap().identity(),
        json!({"bid":555,"air":"2020-02-03","target":target})
    );
    for (field, value) in [
        ("targets", json!([])),
        ("targets", json!([target, target])),
        ("targets", json!([{"type":"movie","id":10}])),
        (
            "verified",
            json!({"type":"tv","id":10,"season":1,"episode":1}),
        ),
        ("air", json!("2020-02-31")),
        ("bangumi_episode", json!(null)),
    ] {
        let mut changed = identity.clone();
        changed[field] = value;
        job.identification = Some(changed);
        assert!(lookup(&job).is_err(), "{field}");
    }
    job.identification = Some(identity);
    job.fields["bangumiId"] = json!("41");
    job.provider = "bangumi".into();
    job.external_id = "41".into();
    assert!(lookup(&job).unwrap().is_some());
    job.locked.push("bangumiId".into());
    assert!(lookup(&job).unwrap().is_none());
    job.locked.clear();
    job.automatic = false;
    assert!(lookup(&job).unwrap().is_none());
    job.external_id = "42".into();
    job.fields["bangumiId"] = json!("42");
    assert!(lookup(&job).unwrap().is_some());
    job.fields["groupId"] = json!("custom");
    assert!(lookup(&job).unwrap().is_none());
}

#[test]
fn subscription_id_is_unambiguous_and_library_relative() {
    assert_eq!(
        bangumi_hint("/tv/A S01E14 [bangumiid=675448].mkv", "/tv"),
        Some("675448")
    );
    assert_eq!(bangumi_hint("/tv/[bangumiid=1]/[bangumiid=2]", "/tv"), None);
    assert_eq!(bangumi_hint("/tv/[bangumiid=0]", "/tv"), None);
    assert_eq!(
        bangumi_hint("/tv/[bangumiid=1]/A", "/tv/[bangumiid=1]"),
        None
    );
}
