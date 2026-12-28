use super::mapping::{clear_previous_episode, enrich, lookup, parse, sidecar};
use super::movie::{merge_link, missing};
use super::{
    Job, bangumi_hint,
    collection::{
        allow_episode_plot, allow_movie_plot, allow_wikidata_movie, allow_wikidata_series,
    },
    policy::{combine, episode_interval, merge, refresh_days},
    save_title_evidence,
    thumbnail::original_url,
    tmdb_hint,
    translation::{
        apply_translations, library_enabled, missing_fields, summary_sources, translation_inputs,
    },
    verified_titles,
};
use chrono::NaiveDate;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn check_title_evidence(job: &mut Job, source: &Value, expected: [bool; 2]) {
    let verified = verified_titles(job, source);
    save_title_evidence(&mut job.fields, verified);
    for (key, valid) in ["_verifiedTitle", "_verifiedOriginal"]
        .into_iter()
        .zip(expected)
    {
        if valid {
            assert_eq!(job.fields[key], true, "{key}");
        } else {
            assert!(job.fields.get(key).is_none(), "{key}");
        }
    }
}

#[test]
fn title_evidence_requires_the_active_provider_value_and_no_lock() {
    let mut job: Job = serde_json::from_value(series_job()).unwrap();
    job.provider = "tvmaze".into();
    job.locked = vec!["original".into()];
    job.fields = json!({
        "title":"我的私有片名","original":"Original",
        "_verifiedTitle":true,"_verifiedOriginal":true
    });
    let mut source = json!({"title":"Official Title","original":"Original","_pendingBangumi":true});
    merge(&mut job.fields, &source, &job.locked, false, &job.language);
    assert_eq!(job.fields["title"], "我的私有片名");
    check_title_evidence(&mut job, &source, [false, false]);
    job.locked.clear();
    check_title_evidence(&mut job, &source, [false, true]);
    job.fields["title"] = source["title"].clone();
    check_title_evidence(&mut job, &source, [true, true]);
    job.locked.push("title".into());
    check_title_evidence(&mut job, &source, [false, true]);
    job.locked.clear();
    check_title_evidence(
        &mut job,
        &json!({"title":42,"original":" "}),
        [false, false],
    );
    check_title_evidence(&mut job, &source, [true, true]);
    source["_mappingConflict"] = json!(true);
    check_title_evidence(&mut job, &source, [false, false]);
}

#[test]
fn translated_title_needs_matching_provenance_even_when_episode_translation_is_pending() {
    let mut job: Job = serde_json::from_value(series_job()).unwrap();
    job.provider = "tvmaze".into();
    let source =
        json!({"title":"Official Title","original":"Original","episodeSummary":"Episode plot."});
    merge(&mut job.fields, &source, &[], false, &job.language);
    let inputs = translation_inputs(&job.fields, &source, &[], &job.language);
    let translated = BTreeMap::from([("title".into(), "公开译名".into())]);
    assert!(apply_translations(
        &mut job.fields,
        &job.language,
        &inputs,
        &translated
    ));
    assert_eq!(job.fields["title"], "公开译名");
    check_title_evidence(&mut job, &source, [true, true]);
    let verified = job.fields.clone();
    for (key, changed) in [
        ("title", json!("手改译名")),
        ("_machine", json!({})),
        ("_machineSource", json!({"title":"Previous title"})),
        ("_machineTarget", json!({"title":"zh-TW"})),
    ] {
        job.fields = verified.clone();
        job.fields[key] = changed;
        check_title_evidence(&mut job, &source, [false, true]);
    }
    job.fields = verified;
    job.fields["original"] = json!("虚构原名");
    job.fields["_machine"]["original"] = json!("虚构原名");
    job.fields["_machineSource"]["original"] = source["original"].clone();
    job.fields["_machineTarget"]["original"] = json!("zh-CN");
    check_title_evidence(&mut job, &source, [true, false]);
    check_title_evidence(&mut job, &json!({}), [false, false]);
}

#[test]
fn private_or_non_provider_refresh_never_keeps_public_title_evidence() {
    let source = json!({"title":"Show","original":"Original"});
    let mut base = series_job();
    base["provider"] = json!("tvmaze");
    base["fields"] = json!({"title":"Show","original":"Original","_verifiedTitle":true,"_verifiedOriginal":true});
    for (key, value) in [
        ("provider", json!("av")),
        ("provider", json!("local")),
        ("public_translation", json!(false)),
        ("root", json!("/media/.private-video")),
        ("path", json!("/media/.PRIVATE-VIDEO/episode.mkv")),
    ] {
        let mut variant = base.clone();
        variant[key] = value;
        let mut job = serde_json::from_value(variant).unwrap();
        check_title_evidence(&mut job, &source, [false, false]);
    }
}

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
fn never_infers_an_episode_plot_and_tracks_only_the_active_summary_source() {
    let mut fields = json!({"title":"Show","summary":"Series plot.","episodeTitle":"Episode"});
    assert!(!missing_fields(&fields, &[], true).contains(&"episodeSummary"));
    let source = json!({"episodeSummary":"Episode plot.",
        "_episodeSummarySource":{"url":"https://en.wikipedia.org/w/index.php?oldid=123#ep1"}});
    merge(&mut fields, &source, &[], false, "zh-CN");
    summary_sources(&mut fields, &source, &[]);
    assert_eq!(fields["_episodeSummarySource"]["translated"], false);
    let raw = translation_inputs(&fields, &source, &[], "zh-CN");
    let translated = BTreeMap::from([("episodeSummary".into(), "本集剧情。".into())]);
    assert!(!apply_translations(&mut fields, "zh-CN", &raw, &translated));
    summary_sources(&mut fields, &source, &[]);
    assert_eq!(fields["_episodeSummarySource"]["translated"], true);
    summary_sources(
        &mut fields,
        &json!({"episodeSummary":"Replacement pending."}),
        &[],
    );
    assert_eq!(
        fields["_episodeSummarySource"]["url"],
        source["_episodeSummarySource"]["url"]
    );
    let official = json!({"episodeSummary":"来源新增的官方中文简介。"});
    merge(&mut fields, &official, &[], false, "zh-CN");
    summary_sources(&mut fields, &official, &[]);
    assert_eq!(fields["episodeSummary"], official["episodeSummary"]);
    assert!(fields.get("_episodeSummarySource").is_none());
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
fn uses_an_explicit_traditional_label_but_still_translates_the_plot() {
    let mut source = json!({"title":"辛特爾","summary":"A journey.","_titleLocale":"zh-TW"});
    let inputs = translation_inputs(&source, &source, &[], "zh-TW");
    assert_eq!(json!(inputs), json!({"summary":"A journey."}));
    source["title"] = json!("Sintel");
    assert_eq!(
        translation_inputs(&source, &source, &[], "zh-TW")["title"],
        "Sintel"
    );
    source["title"] = json!("辛特尔");
    source["_titleLocale"] = json!("zh-CN");
    assert_eq!(
        translation_inputs(&source, &source, &[], "zh-TW")["title"],
        "辛特尔"
    );
}

#[test]
fn retries_untranslated_prose_instead_of_retranslating_a_previous_locale() {
    let source = json!({"title":"Sintel","summary":"New source","original":"Sintel",
        "episodeTitle":"First light","episodeSummary":"The rescue","actors":"Ada",
        "_zh":{"title":true,"summary":true}});
    let mut fields = source.clone();
    fields["title"] = json!("シンテル");
    fields["summary"] = json!("旧简介");
    fields["_machine"] = json!({"title":"シンテル","summary":"旧简介"});
    fields["_machineTarget"] = json!({"title":"ja-JP","summary":"zh-CN"});
    fields["_machineSource"] = json!({"title":"Sintel","summary":"Old source"});
    let texts = translation_inputs(&fields, &source, &[], "zh-CN");
    assert_eq!(texts["title"], "Sintel");
    assert_eq!(texts["summary"], "New source");
    assert!(!texts.contains_key("original"));
    let partial = BTreeMap::from([
        ("title".into(), "辛特尔".into()),
        ("summary".into(), "Still English".into()),
        ("episodeTitle".into(), "晨光".into()),
    ]);
    assert!(apply_translations(&mut fields, "zh-CN", &texts, &partial));
    assert_eq!(fields["title"], "辛特尔");
    assert_eq!(fields["_machineSource"]["title"], "Sintel");
    assert_eq!(fields["summary"], "旧简介");
    assert_eq!(fields["episodeSummary"], "The rescue");
    let outstanding = translation_inputs(&fields, &source, &[], "zh-CN");
    assert!(!outstanding.contains_key("title"));
    assert!(!outstanding.contains_key("episodeTitle"));
    let completed = BTreeMap::from([
        ("summary".into(), "新简介".into()),
        ("episodeSummary".into(), "营救".into()),
    ]);
    assert!(!apply_translations(
        &mut fields,
        "zh-CN",
        &outstanding,
        &completed
    ));
    assert_eq!(fields["_machineTarget"]["summary"], "zh-CN");
    assert_eq!(fields["episodeSummary"], "营救");
    assert_eq!(fields["actors"], "Ada");
}

#[test]
fn keeps_reviewed_english_until_an_updated_summary_is_translated() {
    let mut fields = json!({"summary":"A voyage", "_machine":{"summary":"A voyage"},
        "_machineSource":{"summary":"一次航行"}, "_machineTarget":{"summary":"en-GB"}});
    let new = json!({"summary":"一次环球航行"});
    merge(&mut fields, &new, &[], false, "en-GB");
    assert_eq!(fields["summary"], "A voyage");
    let inputs = translation_inputs(&fields, &new, &[], "en-GB");
    assert_eq!(inputs["summary"], "一次环球航行");
    assert!(apply_translations(
        &mut fields,
        "en-GB",
        &inputs,
        &BTreeMap::new()
    ));
    assert_eq!(fields["summary"], "A voyage");
    let english = BTreeMap::from([("summary".into(), "A voyage around the world".into())]);
    assert!(!apply_translations(&mut fields, "en-GB", &inputs, &english));
    assert_eq!(fields["summary"], "A voyage around the world");
    assert_eq!(fields["_machineSource"]["summary"], "一次环球航行");
    merge(
        &mut fields,
        &json!({"summary":"An official synopsis"}),
        &[],
        false,
        "en-GB",
    );
    assert_eq!(fields["summary"], "An official synopsis");
    assert!(fields["_machine"]["summary"].is_null());
}

#[test]
fn refuses_wrong_script_and_markup_in_translated_descriptions() {
    for (language, expected) in [
        ("ja-JP", "旅の物語"),
        ("ko-KR", "구조 이야기"),
        ("ru-RU", "Путешествие"),
        ("th-TH", "การเดินทาง"),
        ("hi-IN", "यात्रा की कहानी"),
        ("fr-FR", "Le voyage"),
    ] {
        let mut fields = json!({"summary":"原始简介"});
        let inputs = translation_inputs(&fields, &fields, &[], language);
        let wrong_script = if language == "ko-KR" {
            "未翻译"
        } else {
            "미번역"
        };
        for invalid in ["<b>Invalid</b>", "https://example.org/", wrong_script] {
            let wrong = BTreeMap::from([("summary".into(), invalid.into())]);
            assert!(apply_translations(&mut fields, language, &inputs, &wrong));
            assert_eq!(fields["summary"], "原始简介");
        }
        let correct = BTreeMap::from([("summary".into(), expected.into())]);
        assert!(!apply_translations(
            &mut fields,
            language,
            &inputs,
            &correct
        ));
        assert_eq!(fields["summary"], expected);
    }
}

fn series_job() -> Value {
    json!({
        "id":"item","claim":"claim","library_id":"series","queued_ms":0,"revision":1,
        "path":"/media/爱情公寓 (2009) S01E01.mkv","root":"/media","fingerprint":"test",
        "kind":"series","language":"zh-CN","series":"爱情公寓","year":"2009",
        "season":"1","episode":"1","fields":{},"locked":[],"provider":"auto",
        "public_translation":true,"automatic":true,"external_id":"","force_refresh":false,"days":0,"thumbnail":""
    })
}

#[test]
fn private_locked_or_user_supplied_episode_plots_never_trigger_a_public_lookup() {
    let base = series_job();
    let fields = json!({"_tvmazeEpisode":true, "language":"Chinese"});
    let allowed =
        |value, source: &Value| allow_episode_plot(&serde_json::from_value(value).unwrap(), source);
    assert!(allowed(base.clone(), &fields));
    for (key, value) in [
        ("kind", json!("anime")),
        ("automatic", json!(false)),
        ("public_translation", json!(false)),
        ("root", json!("/media/.private-video")),
        ("path", json!("/media/.PRIVATE-VIDEO/episode.mkv")),
        ("locked", json!(["episodeSummary"])),
        ("locked", json!(["episodeTitle"])),
        ("fields", json!({"episodeSummary":"人工简介"})),
        ("fields", json!({"groupId":"different-order"})),
    ] {
        let mut variant = base.clone();
        variant[key] = value;
        assert!(!allowed(variant, &fields), "{key}");
    }
    assert!(!allowed(base.clone(), &json!({"_tvmazeEpisode":false})));
    assert!(!allowed(
        base,
        &json!({"_tvmazeEpisode":true,"episodeSummary":"已有来源"})
    ));
}

#[test]
fn only_an_unbound_public_regular_series_can_resolve_chinese_aliases() {
    let base = series_job();
    let allowed = |value| allow_wikidata_series(&serde_json::from_value(value).unwrap());
    assert!(allowed(base.clone()));
    let mut manual = base.clone();
    manual["provider"] = json!("tvmaze");
    manual["automatic"] = json!(false);
    assert!(allowed(manual));
    for (key, value) in [
        ("kind", json!("anime")),
        ("kind", json!("movie")),
        ("public_translation", json!(false)),
        ("root", json!("/media/.private-video")),
        ("provider", json!("tmdb")),
        ("path", json!("/media/.PRIVATE-VIDEO/episode.mkv")),
        ("season", json!("0")),
        ("episode", json!("")),
        ("external_id", json!("55")),
        ("path", json!("/media/名称 [tmdbid=invalid] S01E01.mkv")),
        ("fields", json!({"mediaType":"movie"})),
        ("fields", json!({"imdb":"tt1234567"})),
        (
            "fields",
            json!({"_remember":{"provider":"tvmaze","id":"55"}}),
        ),
        ("locked", json!(["title"])),
    ] {
        let mut variant = base.clone();
        variant[key] = value;
        assert!(!allowed(variant), "{key}");
    }
}

#[test]
fn only_an_automatic_unbound_public_movie_can_use_wikidata_fallback() {
    let movie = json!({
        "id":"item","claim":"claim","library_id":"movies","queued_ms":0,"revision":1,
        "path":"/media/Sintel (2010).mkv","root":"/media","fingerprint":"test",
        "kind":"movie","language":"zh-CN","series":"Sintel","year":"2010",
        "season":"","episode":"","fields":{},"locked":[],"provider":"auto",
        "automatic":true,"external_id":"","force_refresh":false,"days":0,"thumbnail":""
    });
    assert!(allow_wikidata_movie(
        &serde_json::from_value(movie.clone()).unwrap()
    ));
    let source = json!({"wikidata":"Q925587","date":"2010-09-27","_enwiki":"Sintel","summary":"2010 short film"});
    let mut job: Job = serde_json::from_value(movie.clone()).unwrap();
    assert!(allow_movie_plot(&job, "Q925587", &source));
    assert!(!allow_movie_plot(&job, "Q2", &source));
    job.fields["summary"] = json!("Existing custom summary.");
    assert!(!allow_movie_plot(&job, "Q925587", &source));
    job.provider = "wikidata".into();
    job.external_id = "Q925587".into();
    job.fields = json!({"_automatic":true,"wikidata":"Q925587","summary":"2010 年短片",
        "_machine":{"summary":"2010 年短片"},"_machineSource":{"summary":"2010 short film"}});
    assert!(allow_movie_plot(&job, "Q925587", &source));
    job.locked.push("summary".into());
    assert!(!allow_movie_plot(&job, "Q925587", &source));
    for (key, value) in [
        ("automatic", json!(false)),
        ("provider", json!("local")),
        ("provider", json!("tmdb")),
        ("kind", json!("series")),
        ("year", json!("")),
        ("root", json!("/media/.private-video")),
        ("external_id", json!("Q925587")),
        ("path", json!("/media/Sintel [tmdbid=44].mkv")),
        ("path", json!("/media/[TMDBID=17]/Sintel [tmdbid=44].mkv")),
        ("fields", json!({"_remember":{"provider":"tmdb","id":"42"}})),
        ("fields", json!({"bangumiId":"123"})),
        ("fields", json!({"imdb":"tt1234567"})),
        ("fields", json!({"wikidata":"Q925587"})),
        ("locked", json!(["title"])),
        ("identification", json!({"verified":{"id":42}})),
    ] {
        let mut changed = movie.clone();
        changed[key] = value;
        let job: Job = serde_json::from_value(changed).unwrap();
        assert!(!allow_wikidata_movie(&job), "{key}");
        assert!(!allow_movie_plot(&job, "Q925587", &source), "{key}");
    }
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

#[test]
fn linked_plot_replaces_only_the_original_film_label() {
    let label = json!({"title":"超辉夜姬！","original":"超かぐや姫!","date":"2026-01-22",
        "summary":"2026年日本动画电影","_brief":true,"wikidata":"Q136708889","_automatic":true});
    let tmdb = json!({"_movieId":"1575337","original":"超かぐや姫！","date":"2026-01-01",
        "summary":"少女在月光下遇见了来自另一世界的朋友。","poster":"cover","directors":"导演"});
    let mut fields = label.clone();
    assert!(missing(&fields));
    assert!(merge_link(&mut fields, &tmdb, "tmdb", "1575337", "zh-CN"));
    assert!(!missing(&fields));
    assert_eq!(fields["summary"], tmdb["summary"]);
    assert_eq!(fields["date"], label["date"]);
    assert_eq!(fields["directors"], tmdb["directors"]);
    let mut old = label.clone();
    merge(&mut old, &fields, &["summary".into()], true, "zh-CN");
    assert_eq!(old["summary"], label["summary"]);
    merge(&mut old, &fields, &[], false, "zh-CN");
    assert_eq!(old["summary"], tmdb["summary"]);
    old["summary"] = json!("用户撰写的简介");
    merge(&mut old, &fields, &[], false, "zh-CN");
    assert_eq!(old["summary"], "用户撰写的简介");
}

#[test]
fn linked_movie_rejects_conflicts_before_merging_any_fields() {
    let base = json!({"title":"Film","date":"2026","imdb":"tt1234567","wikidata":"Q1"});
    let candidate = json!({"title":"Film","_movieId":"42","date":"2026","poster":"cover"});
    for (key, value) in [
        ("_movieId", "41"),
        ("date", "2013"),
        ("wikidata", "Q2"),
        ("imdb", "tt2222222"),
        ("title", "Another"),
    ] {
        let mut fields = base.clone();
        let mut other = candidate.clone();
        other[key] = json!(value);
        assert!(!merge_link(&mut fields, &other, "tmdb", "42", "en"));
        assert_eq!(fields, base);
    }
    let mut fields = base;
    fields["summary"] = json!("A complete synopsis.");
    assert!(merge_link(&mut fields, &candidate, "bangumi", "42", "en"));
    assert_eq!(fields["bangumiId"], "42");
    assert_eq!(fields["summary"], "A complete synopsis.");
}
