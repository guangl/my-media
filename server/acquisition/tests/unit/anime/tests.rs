use super::AnimeGuide;
use crate::{
    model, now,
    support::{reply, with_env, with_http},
    tests::service,
};
use axum::http::Response;
use serde_json::{Value, json};
use tempfile::tempdir;

#[test]
fn weekly_schedule_is_scoped_to_one_host_and_never_leaks_to_another() {
    let a = tempdir().unwrap();
    let b = tempdir().unwrap();
    let one = service(&a, false, false);
    let two = service(&b, false, false);
    let mut calls = 0;
    with_http(
        move |req| {
            if req.url().path() != "/" {
                return Err("offline");
            }
            calls += 1;
            match calls {
            1=>Ok(Response::new(r#"<h2>周二</h2><div class="anibt-weekly-slot"><a href="/anime/2"><h3 title="二"></h3></a></div>"#).into()),
            _=>Err("offline"),
        }
        },
        || {
            assert_eq!(one.weekly().len(), 1);
            assert!(two.weekly().is_empty());
            assert_eq!(one.weekly().len(), 1);
            assert!(one.command("discover", &json!({"kind":"anime"})).is_ok());
        },
    );
}
fn metadata(show: &mut Value, info: &mut Value) -> crate::Result<Vec<Value>> {
    super::metadata(show, info, &|_| Ok(None))
}

fn show() -> Value {
    model::build(
        &json!({"kind":"anime","title":"第一部","bgm":1}),
        false,
        false,
    )
    .unwrap()
}
#[test]
fn single_special_uses_one_subject_episode_without_expanding_the_archive_range() {
    let mut v = show();
    v["season"] = json!(0);
    v["total"] = json!(1);
    v["start"] = json!(35);
    v["end"] = json!(35);
    let guide = AnimeGuide {
        first: 35,
        total: 35,
        aired: true,
        archive_first: 1,
    };
    let mut info = json!({});
    assert!(
        super::metadata(&mut v, &mut info, &|_| Ok(Some(guide)))
            .unwrap()
            .is_empty()
    );
    assert_eq!(v["total"], 1);
    assert_eq!(info["aired"], json!([1]));
    assert_eq!(super::episode_offset(&v), 34);
    assert!(metadata(&mut v, &mut info).is_err());
    for conflict in [
        AnimeGuide {
            first: 1,
            total: 1,
            ..guide
        },
        AnimeGuide { total: 36, ..guide },
        AnimeGuide {
            archive_first: 2,
            ..guide
        },
    ] {
        assert_eq!(
            super::metadata(&mut v, &mut info, &|_| Ok(Some(conflict))),
            Err("番剧特别篇映射冲突")
        );
    }
    assert!(
        super::metadata(&mut v, &mut info, &|_| Ok(Some(AnimeGuide {
            aired: false,
            ..guide
        })))
        .is_err()
    );
    for (title, ep, n) in [
        ("[Show][特别篇 30号杀人事件][1080P]", 1, 35),
        ("Show S00E35", 1, 35),
        ("Show S00E01", 1, 0),
        ("Show S01E01", 1, 0),
        ("Show S00E35", 2, 0),
    ] {
        let row = json!({"title":title,"ep":ep,"index":0});
        assert_eq!(super::release_number(&v, &row), n);
    }
    for row in [
        json!({"title":"Show S00E35","ep":1,"index":1}),
        json!({"title":"Show S00E35","ep":1,"index":0,"episodeRange":"1-2"}),
    ] {
        assert_eq!(super::release_number(&v, &row), 0);
    }
}

#[test]
fn metadata_skips_fresh_and_unidentified_shows() {
    let mut info = json!({});
    for mut item in [json!({}), json!({"bgm":0,"automatic":true,"total":12})] {
        assert!(metadata(&mut item, &mut info).unwrap().is_empty());
    }
    assert_eq!(info, json!({}));
    info["metadata"] = json!(now());
    assert!(metadata(&mut show(), &mut info).unwrap().is_empty());
}
#[test]
fn metadata_filters_episodes_and_validates_successors() {
    with_http(
        |r| match r.url().path() {
            "/v0/subjects/1" => {
                reply(json!({"eps":12,"images":{"common":"https://image.test/main"}}))
            }
            "/v0/episodes" => reply(
                json!({"data":[{},{"sort":2.5,"airdate":"2020-01-01"},{"sort":0,"airdate":"2020-01-01"},{"sort":1,"airdate":"2020-01-01"},{"sort":2,"airdate":"2999-01-01"},{"sort":3,"airdate":"invalid"}]}),
            ),
            "/v0/subjects/1/subjects" => reply(
                json!([{},{"relation":"续集","type":1},{"relation":"续集","type":2,"id":0},{"relation":"续集","type":2,"id":1},{"relation":"续集","type":2,"id":2},{"relation":"续集","type":2,"id":3}]),
            ),
            "/v0/subjects/2" => reply(json!({"platform":"映画"})),
            "/v0/subjects/3" => {
                reply(json!({"platform":"TV","images":{"common":"https://image.test/3"}}))
            }
            _ => panic!("{}", r.url()),
        },
        || {
            let mut v = show();
            v["renew"] = json!(true);
            let mut info = json!({});
            let next = metadata(&mut v, &mut info).unwrap();
            assert_eq!(info["aired"], json!([1]));
            assert!(info["metadata"].is_number());
            assert_eq!(v["total"], 12);
            assert_eq!(v["image"], "https://image.test/main");
            assert_eq!(next.len(), 1);
            assert_eq!(next[0]["bgm"], 3);
            assert_eq!(next[0]["season"], 2);
            assert_eq!(next[0]["feeds"][0]["url"], model::feed(3));
            assert_eq!(next[0]["renew"], false);
            v["season"] = json!(999);
            assert!(metadata(&mut v, &mut json!({})).unwrap().is_empty());
        },
    );
}
#[test]
fn metadata_requires_episode_array_and_skips_unreliable_totals() {
    let mut v = show();
    let mut info = json!({});
    with_http(
        |_| reply(json!({})),
        || assert_eq!(metadata(&mut v, &mut info), Err("分集资料无效")),
    );
    assert_eq!(info, json!({}));
    with_env(
        &[
            ("MYMEDIA_METADATA_URL", "https://metadata.test"),
            ("MYMEDIA_METADATA_TOKEN", "secret"),
        ],
        || {
            with_http(
                |r| match r.url().path() {
                    "/mymedia.metadata.v1.MetadataService/Document" => reply(
                        json!({"resultJson":json!({"eps":5001,"images":{"common":"http://image.test"}}).to_string()}),
                    ),
                    "/mymedia.metadata.v1.MetadataService/Subscription" => {
                        reply(json!({"resultJson":json!({"data":[]}).to_string()}))
                    }
                    _ => panic!("{}", r.url()),
                },
                || {
                    v["automatic"] = json!(false);
                    for offset in [0, 10] {
                        v["feeds"][0]["offset"] = json!(offset);
                        assert!(metadata(&mut v, &mut json!({})).unwrap().is_empty());
                        assert_eq!(v["total"], 0);
                        assert_eq!(v["image"], "");
                    }
                },
            )
        },
    );
}

#[test]
fn only_verified_regular_episodes_confirm_a_finale() {
    let past = "2000-01-01";
    let one = json!({"type":0,"subject_id":1,"sort":1,"airdate":past});
    let two = json!({"sort":2,"airdate":past});
    for (eps, confirmed) in [
        (json!({"total":2,"offset":0,"data":[two,one]}), true),
        (json!({"total":3,"data":[one,two]}), false),
        (json!({"offset":1,"data":[one,two]}), false),
        (json!({"data":[one,one]}), false),
        (json!({"data":[one]}), false),
        (
            json!({"data":[one,{"sort":2,"airdate":"2999-01-01"}]}),
            false,
        ),
        (json!({"data":[one,{"sort":2}]}), false),
        (json!({"data":[one,{"sort":2.5}]}), false),
        (json!({"data":[one,{"sort":3,"airdate":past}]}), false),
    ] {
        with_http(
            move |req| match req.url().path() {
                "/v0/subjects/1" => reply(json!({"id":1,"eps":2})),
                "/v0/episodes" => reply(eps.clone()),
                _ => panic!(),
            },
            || {
                let mut v = show();
                v["total"] = json!(2);
                let mut info = json!({"confirmedTotal":2});
                metadata(&mut v, &mut info).unwrap();
                assert_eq!(info["confirmedTotal"] == 2, confirmed);
            },
        );
    }
}

#[test]
fn a_mapped_cour_requires_agreement_with_the_season_and_offset() {
    with_http(
        |req| match req.url().path() {
            "/v0/subjects/1" => reply(json!({"id":1,"eps":2})),
            "/v0/episodes" => reply(
                json!({"data":[{"sort":40,"airdate":"2020-01-01"},{"sort":41,"airdate":"2020-01-08"}]}),
            ),
            _ => panic!(),
        },
        || {
            for (first, total, aired, offset, existing, confirmed) in [
                (13, 14, true, -27, 2, true),
                (13, 14, true, -27, 0, true),
                (13, 14, false, -27, 0, false),
                (13, 15, true, -27, 0, false),
                (1, 14, true, -27, 0, false),
                (13, 14, true, -28, 0, false),
                (13, 14, true, -27, 25, false),
                (13, 13, true, -27, 0, false),
            ] {
                let mut v = show();
                v["total"] = json!(existing);
                v["feeds"] =
                    json!([{"url":"backup","offset":0},{"url":model::feed(1),"offset":offset}]);
                let mut info = json!({});
                super::metadata(&mut v, &mut info, &|_| {
                    Ok(Some(AnimeGuide {
                        archive_first: 0,
                        first,
                        total,
                        aired,
                    }))
                })
                .unwrap();
                assert_eq!(info["confirmedTotal"].is_number(), confirmed);
                if confirmed {
                    assert_eq!(v["total"], 14);
                }
            }
        },
    );
}

#[test]
fn mismatched_subjects_and_failed_metadata_cannot_reuse_an_old_finale() {
    for bad in ["subject", "episode", "alternate", "offline"] {
        with_http(
            move |req| match req.url().path() {
                "/v0/subjects/1" if bad == "subject" => reply(json!({"id":2})),
                "/v0/subjects/1" => reply(json!({"eps":1})),
                "/v0/episodes" if bad == "episode" => reply(json!({"data":[{"subject_id":2}]})),
                "/subject/1/ep" if bad == "alternate" => reply(json!({"id":2})),
                _ => Err("offline"),
            },
            || {
                let mut info = json!({"confirmedTotal":1,"displayTotal":1});
                assert!(metadata(&mut show(), &mut info).is_err());
                assert!(info["confirmedTotal"].is_null());
            },
        );
    }
}

#[test]
fn a_verified_local_archive_completes_the_mapped_season_without_network() {
    let mut v = show();
    v["feeds"][0]["offset"] = json!(-27);
    let mut info = json!({});
    let mapped = AnimeGuide {
        first: 13,
        total: 24,
        aired: true,
        archive_first: 40,
    };
    super::metadata(&mut v, &mut info, &|_| Ok(Some(mapped))).unwrap();
    assert_eq!(v["total"], 24);
    assert_eq!(info["aired"], json!((40..=51).collect::<Vec<_>>()));
    assert_eq!(info["confirmedTotal"], 24);
    for bad in [
        AnimeGuide {
            archive_first: 39,
            ..mapped
        },
        AnimeGuide {
            total: 5001,
            ..mapped
        },
    ] {
        assert!(super::metadata(&mut v, &mut json!({}), &|_| Ok(Some(bad))).is_err());
    }
    v["renew"] = json!(true);
    assert!(super::metadata(&mut v, &mut json!({}), &|_| Ok(Some(mapped))).is_err());
}

#[test]
fn split_season_keeps_prior_episodes_and_rejects_ambiguous_numbers() {
    let mut item = show();
    item["season"] = json!(3);
    item["start"] = json!(13);
    item["total"] = json!(25);
    item["feeds"][0]["offset"] = json!(-24);
    for (ep, title, expected) in [
        (37, "Show", 13),
        (49, "Show", 25),
        (1, "Show", 13),
        (12, "Show", 24),
        (13, "Show", 0),
        (13, "Show S03E13", 13),
        (1, "Show S03E13", 13),
        (1, "Show S02E13", 0),
        (37, "Show S03E13", 13),
        (1, "Show S03E12", 0),
        (1, "Show S03E15", 0),
        (14, "Show", 14),
        (36, "Show", 0),
        (0, "Show", 0),
    ] {
        assert_eq!(
            super::release_number(&item, &json!({"ep":ep,"title":title})),
            expected,
            "{ep} {title}"
        );
    }
    item["corrections"] = json!({"Show":25});
    assert_eq!(
        super::release_number(&item, &json!({"ep":13,"title":"Show"})),
        25
    );
    item["automatic"] = json!(false);
    assert_eq!(
        super::release_number(&item, &json!({"ep":1,"title":"Other"})),
        -23
    );
}

#[test]
fn automatic_whole_season_calendar_matches_normalized_feed() {
    with_http(
        |req| match req.url().path() {
            "/v0/subjects/1" => reply(json!({"id":1,"eps":2})),
            "/v0/episodes" => reply(
                json!({"data":[{"sort":51,"airdate":"2020-01-01"},{"sort":52,"airdate":"2020-01-08"}]}),
            ),
            _ => panic!(),
        },
        || {
            let mut item = show();
            item["season"] = json!(3);
            item["total"] = json!(2);
            let mut info = json!({});
            metadata(&mut item, &mut info).unwrap();
            assert_eq!(info["aired"], json!([1, 2]));
            assert_eq!(info["confirmedTotal"], 2);
            item["automatic"] = json!(false);
            let mut info = json!({});
            metadata(&mut item, &mut info).unwrap();
            assert_eq!(info["aired"], json!([51, 52]));
            assert!(info["confirmedTotal"].is_null());
        },
    );
}

#[test]
fn split_numbering_only_applies_to_automatic_subject_feeds() {
    let mut item = show();
    item["season"] = json!(3);
    item["total"] = json!(25);
    let row = json!({"ep":1,"title":"Show"});
    item["start"] = json!(13);
    assert_eq!(super::release_number(&item, &row), 1);
    item["feeds"][0]["offset"] = json!(-24);
    item["start"] = json!(1);
    assert_eq!(super::release_number(&item, &row), -23);
    item["start"] = json!(13);
    item["feeds"][0]["url"] = json!("https://feed.example/custom");
    assert_eq!(super::release_number(&item, &row), -23);
}

#[test]
fn calendar_keeps_absolute_numbers_for_custom_or_unconfirmed_seasons() {
    with_http(
        |req| match req.url().path() {
            "/v0/subjects/1" => reply(json!({"id":1,"eps":2})),
            "/v0/episodes" => reply(json!({"data":[
                {"sort":51,"airdate":"2020-01-01"},{"sort":52,"airdate":"2020-01-08"}
            ]})),
            _ => panic!(),
        },
        || {
            let mut base = show();
            base["season"] = json!(2);
            base["total"] = json!(2);
            for change in [
                json!({"start":2}),
                json!({"total":3}),
                json!({"feeds":[{"url":"custom"}]}),
                json!({"feeds":[base["feeds"][0],{"url":"custom"}]}),
            ] {
                let mut item = base.clone();
                crate::merge(&mut item, change);
                let mut info = json!({});
                metadata(&mut item, &mut info).unwrap();
                assert_eq!(info["aired"], json!([51, 52]));
                assert!(info["confirmedTotal"].is_null());
            }
            let mut info = json!({});
            super::metadata(&mut base, &mut info, &|_| Err("unavailable")).unwrap();
            assert_eq!(info["aired"], json!([51, 52]));
            assert!(info["confirmedTotal"].is_null());
        },
    );
}

#[test]
fn calendar_keeps_season_numbers_when_they_already_start_at_one() {
    let mut item = show();
    item["season"] = json!(2);
    item["total"] = json!(2);
    let mut info = json!({});
    super::metadata(&mut item, &mut info, &|_| {
        Ok(Some(AnimeGuide {
            first: 1,
            total: 2,
            aired: true,
            archive_first: 1,
        }))
    })
    .unwrap();
    assert_eq!(info["aired"], json!([1, 2]));
    assert_eq!(info["confirmedTotal"], 2);
}
