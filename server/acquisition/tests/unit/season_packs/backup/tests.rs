use super::{candidates, replacement};
use crate::{
    downloads::torrent_hash,
    season_packs::tests::{data, doc, sample, show},
    support::{reply, with_env, with_http},
};
use serde_json::json;
use std::collections::BTreeSet;
#[test]
fn matches_only_seeded_untried_seasons() {
    let h = "a".repeat(40);
    let row = format!(
        r#"<table><tr><td><a title="12.3 Criminal Lawyer S02 WEB" href="magnet:?xt=urn:btih:{h}">Link</a></td><td title="987 Bytes">Size</td><td>Date</td><td>2</td></tr></table>"#
    );
    let title = "12.3: Criminal Lawyer";
    assert_eq!(candidates(&row, title, 2, BTreeSet::new()), [h.as_str()]);
    assert!(candidates(&row, title, 1, BTreeSet::new()).is_empty());
    assert!(candidates(&row, "Criminal Lawyer", 2, BTreeSet::new()).is_empty());
    assert!(candidates(&row.replace(">2<", ">0<"), title, 2, BTreeSet::new()).is_empty());
    assert!(candidates(&row.replace(">2<", ">?<"), title, 2, BTreeSet::new()).is_empty());
    assert!(candidates(&row, title, 2, BTreeSet::from([h])).is_empty());
}

#[test]
fn replacement_skips_partial_or_ineligible_seasons() {
    let state = json!({"status":{"s":{"aired":[1,2]}}});
    let check = |row, st| assert_eq!(replacement(&row, &st, "s", &[]), Ok(None));
    check(show(), state.clone());
    with_env(&[("VIDEO_SEASON_PACKS", "1")], || {
        check(json!({}), state.clone());
        let mut skipped = show();
        skipped["skip"] = json!([1]);
        check(skipped, state.clone());
        check(show(), json!({"history":{"s":{"1":true}}}));
        check(show(), json!({}));
        with_http(|_| reply(json!({})), || check(show(), state));
    });
}

#[test]
fn replacement_tries_only_unreserved_sources_and_validates_every_manifest() {
    let bytes = sample();
    let digest = torrent_hash(&bytes).unwrap();
    let mut row = show();
    row["_exclude"] = json!(["a".repeat(40)]);
    let tasks = [json!({"hash":"B".repeat(40)})];
    let mut state =
        json!({"status":{"s":{"aired":[1,2]}},"jobs":{"other":{"_expected":"c".repeat(40)}}});
    let html=["a".repeat(40),"b".repeat(40),"c".repeat(40),"d".repeat(40),"e".repeat(40),digest.clone()]
        .iter().map(|h|format!(r#"<table><tr><td><a title="12.3 Some Name S02" href="magnet:?xt=urn:btih:{h}">Link</a></td><td title="987 Bytes">Size</td><td>Date</td><td>2</td></tr></table>"#)).collect::<String>();
    with_env(&[("VIDEO_SEASON_PACKS", "1")], || {
        with_http(
            move |r| match r.url().host_str().unwrap() {
                "api.tvmaze.com" => reply(doc()),
                "knaben.org" => Ok(axum::http::Response::new(html.clone()).into()),
                "itorrents.net" if r.url().path().contains(&"D".repeat(40)) => Err("unavailable"),
                "itorrents.net" if r.url().path().contains(&"E".repeat(40)) => reply(json!({})),
                "itorrents.net" => Ok(axum::http::Response::new(bytes.clone()).into()),
                _ => panic!("unexpected {r:?}"),
            },
            || {
                let result = replacement(&row, &state, "s", &tasks).unwrap().unwrap();
                with_env(&[("MYMEDIA_METADATA_URL", "http://metadata:8789")], || {
                    let with_metadata = replacement(&row, &state, "s", &tasks).unwrap();
                    assert_eq!(with_metadata.as_ref(), Some(&result));
                });
                assert_eq!(result["_pack"]["digest"], digest);
                assert_eq!(result["_episodes"], json!([1, 2]));
                assert_eq!(result["size"], 2097152);
                state["jobs"]["last"] = json!({"_expected":digest});
                assert_eq!(replacement(&row, &state, "s", &tasks), Ok(None));
            },
        )
    });
}

#[test]
fn replacements_retain_sidecars_for_disjoint_gaps_and_skip_a_finished_season() {
    let bytes = data(&[
        "12.3.Some.Name.S02EP01.mkv",
        "12.3.Some.Name.S02EP02.mkv",
        "12.3.Some.Name.S02EP03.mkv",
        "12.3.Some.Name.S02EP03.Cht.srt",
    ]);
    let digest = torrent_hash(&bytes).unwrap();
    let mut row = show();
    row["total"] = json!(3);
    let mut st = json!({"status":{"s":{"aired":[1,2,3]}},"history":{"s":{"2":{"path":"two.mkv"}}}});
    let html = format!(
        r#"<table><tr><td><a title="12.3 Some Name S02" href="magnet:?xt=urn:btih:{digest}">Link</a></td><td title="987 Bytes">Size</td><td>Date</td><td>1</td></tr></table>"#
    );
    with_env(&[("VIDEO_SEASON_PACKS", "1")], || {
        with_http(
            move |r| match r.url().host_str().unwrap() {
                "api.tvmaze.com" => reply(doc()),
                "knaben.org" => Ok(axum::http::Response::new(html.clone()).into()),
                "itorrents.net" => Ok(axum::http::Response::new(bytes.clone()).into()),
                host => panic!("{host}"),
            },
            || {
                let next = replacement(&row, &st, "s", &[]).unwrap().unwrap();
                assert_eq!(next["_episodes"], json!([1, 3]));
                assert_eq!(next["size"], 3 * 1048576);
                assert!(next["_selectFeature"].is_object());
            },
        );
        st["history"]["s"] = json!({"1":{},"2":{},"3":{}});
        assert_eq!(replacement(&row, &st, "s", &[]), Ok(None));
    });
}
