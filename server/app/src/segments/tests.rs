use super::{Entry, community::Identity};
use serde_json::json;

#[test]
fn long_themes_respect_edits_and_policy_and_leave_postcredits() {
    let mut entry:Entry=serde_json::from_value(json!({
"id":"test","version":"v","revision":1,"duration":1420,"episode":"11","series":"Example","season":"1","generation":0,
"opening":"first","ending":"first","detected":{},"edits":{},
"analysis":{"status":"done","candidates":[
{"kind":"op","start":17,"end":108,"theme":true,"bounded":true},
{"kind":"ed","start":1328,"end":1415,"theme":true,"bounded":true}]}
})).unwrap();
    let report = entry.report();
    assert_eq!(report["segments"][0]["action"], "auto");
    assert_eq!(report["segments"][0]["end"], 106.);
    assert_eq!(report["segments"][1]["start"], 1330.);
    assert_eq!(report["segments"][1]["end"], 1413.);
    assert_eq!(report["segments"][0]["start"], 19.);
    entry.analysis.as_mut().unwrap()["candidates"][0]["bounded"] = json!(null);
    assert_eq!(entry.report()["segments"][0]["action"], "manual");
    entry.edits.insert("op".into(), None);
    entry.ending = "manual".into();
    let report = entry.report();
    assert_eq!(report["segments"].as_array().unwrap().len(), 1);
    assert_eq!(report["segments"][0]["action"], "manual");
    entry.analysis.as_mut().unwrap()["candidates"][1]["manualOnly"] = json!(true);
    assert_eq!(entry.report()["segments"], json!([]));
}

#[test]
fn reads_series_ids_without_mixing_an_unrelated_sidecar() {
    let mut ids = Identity::default();
    ids.nfo(r#"<tvshow><uniqueid type="tmdb">313346</uniqueid><actor><uniqueid type="imdb">tt0000001</uniqueid></actor></tvshow>"#);
    assert_eq!(ids.tmdb, "313346");
    ids.nfo("<tvshow><tmdbid>222</tmdbid><imdbid>tt11111111</imdbid></tvshow>");
    assert!(ids.imdb.is_empty());
    ids.nfo(r#"<tvshow><uniqueid type="imdb">tt43691412</uniqueid></tvshow>"#);
    assert_eq!(ids.imdb, "tt43691412");
}

#[test]
fn community_skips_require_matching_bounds_and_respect_local_choices() {
    let mut entry:Entry=serde_json::from_value(json!({
        "id":"test","version":"v","revision":1,"duration":1420.032,"episode":"11","series":"Example","season":"1","generation":0,
        "opening":"auto","ending":"auto","detected":{},"edits":{}
    })).unwrap();
    entry.online.intro = json!({"intro":{"start_ms":16000,"end_ms":106042},"outro":{"start_ms":1330042,"end_ms":1420038}});
    entry.online.tidb = json!({"intro":[{"start_ms":16002,"end_ms":105646}],"credits":[{"start_ms":1330029,"end_ms":null}]});
    let report = entry.report();
    assert_eq!(report["segments"][0]["source"], "community");
    assert_eq!(report["segments"][0]["action"], "auto");
    assert_eq!(report["segments"][0]["end"], 105.646);
    assert_eq!(report["segments"][1]["action"], "manual");
    assert_eq!(report["segments"][1]["end"], 1420.032);
    entry.analysis = Some(json!({"candidates":[{"kind":"op","manualOnly":true}]}));
    assert_eq!(entry.report()["segments"][0]["action"], "manual");
    entry.analysis = None;
    entry.online.intro = json!({"intro":{"start_ms":0,"end_ms":36000}});
    assert_eq!(entry.report()["segments"], json!([]));
    entry.online.intro = json!(null);
    assert_eq!(entry.report()["segments"][0]["source"], "theintrodb");
    entry.edits.insert("op".into(), None);
    assert_eq!(entry.report()["segments"], json!([]));
}

#[test]
fn protects_epilogue_and_offers_manual_recap() {
    let entry:Entry=serde_json::from_value(json!({"id":"test","version":"v","revision":1,"duration":1300,"episode":"3","series":"test","season":"1","generation":0,
    "opening":"auto","ending":"auto","detected":{},"edits":{},"analysis":{"status":"done","candidates":[
    {"kind":"recap","start":0,"end":10},{"kind":"ed","start":1200,"end":1300,"theme":true,"bounded":true,"protectedFrom":1280}]}})).unwrap();
    let report = entry.report();
    assert_eq!(report["segments"][0]["action"], "manual");
    assert_eq!(report["segments"][1]["end"], 1278.);
}
