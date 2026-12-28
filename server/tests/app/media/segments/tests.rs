use super::{Entry, community::Identity, fingerprint::caption_bounds};
use metadata_providers::segments::Segment;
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
    entry.online.segments = vec![
        Segment {
            kind: "op".into(),
            start: 16.002,
            end: 105.646,
            source: "community".into(),
            ..Default::default()
        },
        Segment {
            kind: "ed".into(),
            start: 1330.042,
            end: 1420.032,
            source: "introdb".into(),
            ..Default::default()
        },
    ];
    let report = entry.report();
    assert_eq!(report["segments"][0]["source"], "community");
    assert_eq!(report["segments"][0]["action"], "auto");
    assert_eq!(report["segments"][0]["end"], 105.646);
    assert_eq!(report["segments"][1]["action"], "manual");
    assert_eq!(report["segments"][1]["end"], 1420.032);
    entry.analysis = Some(json!({"candidates":[{"kind":"op","manualOnly":true}]}));
    assert_eq!(entry.report()["segments"][0]["action"], "manual");
    entry.analysis = None;
    entry.online.segments.truncate(1);
    entry.online.segments[0].source = "theintrodb".into();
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

#[test]
fn caption_themes_require_parallel_cues_without_intervening_dialogue() {
    let mut text = String::new();
    for style in ["EDC1", "EDJ1"] {
        for i in 0..11 {
            let start = i * 6;
            let end = start + 6;
            text.push_str(&format!(
                "Dialogue: 0,0:{}:{:02}.00,0:{}:{:02}.00,{style},\n",
                start / 60,
                start % 60,
                end / 60,
                end % 60
            ));
        }
    }
    assert!(caption_bounds(&text, "ed").is_none());
    text.push_str("Dialogue: 0,0:01:08.00,0:01:11.00,Default,\n");
    assert_eq!(caption_bounds(&text, "ed"), Some((0., 66.)));
    assert!(caption_bounds(&text, "op").is_none());
    assert!(caption_bounds(&text.replace("EDJ1", "EDC1"), "ed").is_none());
    text.push_str("Dialogue: 0,0:00:12.00,0:00:15.00,Default,\n");
    assert!(caption_bounds(&text, "ed").is_none());
}

#[test]
fn exact_caption_markers_preserve_dialogue_and_series_policy() {
    let mut entry:Entry=serde_json::from_value(json!({
        "id":"test","version":"v","revision":1,"duration":1420,"episode":"10","series":"Example","season":"1","generation":0,
        "opening":"auto","ending":"auto","detected":{},"edits":{},
        "analysis":{"status":"done","candidates":[
          {"kind":"ed","source":"subtitle","start":1269.6,"end":1338.38,"theme":true,"bounded":true}]}
    })).unwrap();
    let report = entry.report();
    assert_eq!(report["segments"][0]["action"], "auto");
    assert_eq!(report["segments"][0]["source"], "subtitle");
    assert_eq!(report["segments"][0]["start"], 1269.6);
    assert_eq!(report["segments"][0]["end"], 1338.38);
    entry.ending = "off".into();
    assert_eq!(entry.report()["segments"][0]["action"], "off");
    entry.edits.insert("ed".into(), None);
    assert_eq!(entry.report()["segments"], json!([]));
}
