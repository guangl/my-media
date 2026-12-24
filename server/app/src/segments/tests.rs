use super::{Entry, community::Identity, fingerprint};
use serde_json::json;

fn align(a: &[u64], b: &[u64]) -> Option<(f64, f64)> {
    fingerprint::align(a, b, false).map(|(start, end, _)| (start, end))
}

#[test]
fn aligns_visual_signatures_across_small_encoding_changes() {
    let mut a = vec![0; 16];
    a.extend((1..=80u64).map(|i| i.wrapping_mul(0x9876543210abcdef)));
    let b: Vec<_> = a[16..].iter().map(|i| i ^ 7).chain([0; 16]).collect();
    assert_eq!(fingerprint::align(&a, &b, true), Some((4., 24., false)));
    assert_eq!(align(&a, &b), None);
}

#[test]
fn aligns_variable_intros_and_rejects_silence_and_duplicates() {
    let theme: Vec<u64> = (1..=80).map(|i| i * 379).collect();
    let mut first = vec![0; 16];
    first.extend(&theme);
    let mut second = vec![0; 32];
    second.extend(&theme);
    assert_eq!(align(&first, &second), Some((4., 24.)));
    assert_eq!(align(&second, &first), Some((8., 28.)));
    assert_eq!(align(&theme, &theme), None);
    assert_eq!(align(&[0; 100], &[0; 100]), None);
    assert_eq!(align(&[5; 100], &[5; 110]), None);
    assert_eq!(align(&[], &theme), None);
}

// Matching music before and after a mix change, with half of the middle
// fingerprints still within the original audio tolerance.
fn mixed_theme() -> (Vec<u64>, Vec<u64>) {
    let mut a = vec![0; 16];
    a.extend((1..=80u64).map(|i| (i * 40503) & 0xffff));
    let mut b = a[16..].to_vec();
    for (i, value) in b[28..52].iter_mut().enumerate() {
        *value ^= [0xff, 0xff, 1, 2][i % 4];
    }
    b.extend([0; 16]);
    (a, b)
}

#[test]
fn recovers_interrupted_audio_only_on_the_same_diagonal() {
    let (a, mut b) = mixed_theme();
    assert_eq!(fingerprint::align(&a, &b, false), Some((4., 24., true)));
    assert_eq!(align(&b, &a), Some((0., 20.)));
    assert_eq!(fingerprint::align(&a, &b, true), None);
    assert_eq!(align(&a[16..], &b[..80]), None);
    b.insert(52, 0xff);
    assert_eq!(align(&a, &b), None);
}

#[test]
fn rejects_unrelated_or_silent_middle_and_isolated_matches() {
    let (a, b) = mixed_theme();
    for replacement in [0, 0xffff] {
        let mut unrelated = b.clone();
        unrelated[28..52].fill(replacement);
        assert_eq!(align(&a, &unrelated), None);
    }
    let mut silence = b.clone();
    silence[31] = 0;
    assert_eq!(align(&a, &silence), None);
    // Neither a single run nor two short clips count for twelve seconds.
    assert_eq!(align(&a, &b[..52]), None);
    assert_eq!(align(&a, &b[..70]), None);
    assert_eq!(align(&a[21..], &b[..76]), None);
}

#[test]
fn rejects_stationary_audio_on_either_side_of_an_overlay() {
    for range in [0..28, 52..80] {
        let (mut a, mut b) = mixed_theme();
        a[16 + range.start..16 + range.end].fill(0x1234);
        b[range].fill(0x1234);
        assert_eq!(align(&a, &b), None);
    }
}

#[test]
fn rejects_sparse_or_prolonged_gaps_even_when_both_flanks_match() {
    // XOR masks 1 and 3 stand for a near-match and a miss respectively.
    let mut unrelated_scene = vec![1; 24];
    unrelated_scene[8..14].fill(3);
    for (side, masks) in [
        (28, [3, 3, 3, 1].repeat(6)),  // less than half near-match
        (28, unrelated_scene),         // 1.5 seconds of consecutive misses
        (24, [3, 3, 1, 1].repeat(9)),  // gap exceeds two thirds of matched length
        (36, [3, 3, 1, 1].repeat(11)), // more than ten seconds
    ] {
        let mut a = vec![0; 16];
        a.extend((1..=(side * 2 + masks.len()) as u64).map(|i| (i * 40503) & 0xffff));
        let mut b = a.clone();
        for (value, mask) in b[16 + side..].iter_mut().zip(masks) {
            *value ^= mask;
        }
        assert_eq!(align(&a, &b), None);
    }
}

#[test]
fn finds_long_theme_after_different_cold_opens_and_ignores_noise() {
    let theme: Vec<_> = (1..=360u64)
        .map(|i| i.wrapping_mul(0x9e3779b97f4a7c15) >> 48)
        .collect();
    let mut a = vec![0; 68];
    a.extend_from_slice(&theme);
    a.extend([0; 200]);
    let mut b = vec![0; 444];
    b.extend(theme.iter().map(|v| v ^ 0x1011));
    assert_eq!(fingerprint::theme(&a, &b), Some((17., 107.25)));
    // Weakly correlated dialogue used to extend a theme by ten seconds.
    let mut padded = b.clone();
    let mut lead = a.clone();
    for i in 28..68 {
        lead[i] = theme[i];
        padded[i + 376] = theme[i] ^ 0x3f;
    }
    assert_eq!(fingerprint::theme(&lead, &padded), Some((17., 107.25)));
    assert_eq!(fingerprint::theme(&a, &a), None);
    assert_eq!(fingerprint::theme(&a, &[0; 500]), None);
    assert_eq!(fingerprint::theme(&a, &b[..560]), None);
    b.reverse();
    assert_eq!(fingerprint::theme(&a, &b), None);
}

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
fn recognizes_reordered_shots_only_at_story_boundaries() {
    let story: Vec<_> = (1..=130u64)
        .map(|i| i.wrapping_mul(0x9876543210abcdef))
        .collect();
    let mut clips = story[60..72].to_vec();
    clips.extend([0; 4]);
    clips.extend(&story[10..22]);
    let mut opening = clips.clone();
    opening.extend([0; 40]);
    assert_eq!(fingerprint::montage(&opening, &story, true), Some((0., 7.)));
    assert_eq!(fingerprint::montage(&opening, &story, false), None);
    let mut preview = vec![0; 40];
    preview.extend(clips);
    assert_eq!(
        fingerprint::montage(&preview, &story, false),
        Some((10., 17.))
    );
    assert_eq!(fingerprint::montage(&[3; 60], &[3; 90], true), None);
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
