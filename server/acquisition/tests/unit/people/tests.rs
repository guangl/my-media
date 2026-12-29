use super::{append, collect_works, command, marker, name, pending, remember, resolve, search};
use crate::{
    Acquisition, Result, entries, merge, now, num, rows, s,
    support::{reply, with_env, with_http},
};
use reqwest::blocking::Response;
use serde_json::{Value, json};
use std::sync::Arc;
use tempfile::TempDir;

fn credits(rule: &Value, refresh: bool) -> Result<Vec<Value>> {
    super::credits(crate::gateways::sources(), rule, refresh, &mut Value::Null)
}

fn private_works(site: &str, key: &str, person: &str) -> Result<Vec<Value>> {
    let mut rule = json!({});
    if !person.is_empty() {
        rule["name"] = json!(person)
    }
    super::private_works(site, key, &rule, &mut Value::Null)
}

fn service(dir: &TempDir, preview: bool, private: bool) -> Arc<Acquisition> {
    Acquisition::open(
        dir.path().join("people.json"),
        "test-secret-0123456".into(),
        preview,
        private,
    )
    .unwrap()
    .0
}

fn html(body: impl Into<String>) -> Result<Response> {
    Ok(axum::http::Response::builder()
        .status(200)
        .body(body.into())
        .unwrap()
        .into())
}

#[test]
fn validates_names_and_limits_private_search_to_recognized_pages_and_exact_names() {
    for invalid in ["  ", &"人".repeat(121), "a\nb"] {
        assert!(name(&json!(invalid)).is_err());
    }
    assert_eq!(name(&json!("  Test   Person ")).unwrap(), "Test Person");
    for query in ["https://example.invalid/", "%2f", "／"] {
        assert!(search(crate::gateways::sources(), "av", query).is_err());
    }
    let profile = "https://www.javdatabase.com/idols/test/";
    with_http(
        |_| Err("unavailable"),
        || {
            assert!(search(crate::gateways::sources(), "av", profile).is_err());
            assert!(search(crate::gateways::sources(), "av", "Demo").is_err());
        },
    );
    with_http(
        |_| html("<h1>Other</h1>"),
        || assert!(search(crate::gateways::sources(), "av", profile).is_err()),
    );
    with_http(
        |req| match req.url().path() {
            "/idols/test/" => html(
                "<link rel=canonical href='https://www.javdatabase.com/idols/test/'><main><section class=entry-content><h1 class=idol-name> Test </h1></section></main>",
            ),
            "/search" => html(
                "<a href='/actors/a'>Demo</a><a href='/actors/b'>Other</a><a href='/actors/a/b'>Demo</a>",
            ),
            path => panic!("unexpected path {path}"),
        },
        || {
            assert_eq!(
                search(crate::gateways::sources(), "av", profile).unwrap(),
                json!([{"name":"Test","ref":"javdatabase:test","hint":"JavDatabase · Test"}])
            );
            assert_eq!(
                search(crate::gateways::sources(), "av", "demo").unwrap(),
                json!([{"name":"demo","ref":"javdb:a","hint":""}])
            );
        },
    );
}

#[test]
fn private_credits_require_canonical_page_name_and_new_codes() {
    with_http(
        |_| Err("offline"),
        || assert!(private_works("javdb", "test", "").is_err()),
    );
    for html_text in [
        "",
        "<link rel=canonical href='https://example.invalid'>",
        "<link rel=canonical href='https://javdb.com/actors/test'>",
    ] {
        with_http(
            move |_| html(html_text),
            || assert!(private_works("javdb", "test", "").is_err()),
        );
    }
    with_http(
        |req| {
            let page = format!("<link rel=canonical href='{}'>", req.url());
            let body = match req.url().path() {
                "/idols/test/" => {
                    "<main><div class=entry-content><h1 class=idol-name>Demo</h1><div class=facetwp-template><div class=card><div class=pcard><a class=cut-text href='/movies/demo101/'>DEMO-101</a></div></div></div></div></main>"
                }
                "/actors/test" => {
                    "<div class=movie-list><a href='/v/key'><div class=video-title><strong>Demo-001</strong><strong>DEMO-001</strong><strong>invalid</strong></div></a></div>"
                }
                "/star/test" => {
                    "<a class=movie-box><date>DEMO-002</date><date>2099-01-02</date></a><a rel=next href='/star/test/2'>Next</a>"
                }
                "/star/test/2" => {
                    "<a class=movie-box><date>DEMO-003</date><date>2099-01-02</date><date>2099-01-03</date></a><a rel=next href='/star/test/2'>Repeat</a>"
                }
                path => panic!("unexpected path {path}"),
            };
            html(page + body)
        },
        || {
            assert!(private_works("javdatabase", "test", "Other").is_err());
            for person in ["", "Demo"] {
                assert_eq!(
                    private_works("javdatabase", "test", person).unwrap()[0]["ref"],
                    "av:DEMO-101"
                );
            }
            let list = credits(&json!({"kind":"av","ref":"javdb:test"}), false).unwrap();
            assert_eq!(
                list,
                [json!({"kind":"av","ref":"av:DEMO-001","title":"DEMO-001"})]
            );
            let works = private_works("javbus", "test", "").unwrap();
            assert_eq!(works.len(), 2);
            assert_eq!(works[0]["releaseDate"], "2099-01-02");
            assert!(works[1]["releaseDate"].is_null());
        },
    );
}

#[test]
fn refuses_incomplete_private_pagination() {
    with_http(
        |req| {
            let page: usize = req
                .url()
                .query_pairs()
                .find(|(k, _)| k == "page")
                .map_or(1, |(_, value)| value.parse().unwrap());
            html(format!(
                "<link rel=canonical href='{}'><div class=movie-list><a href='/v/key'><div class=video-title><strong>DEMO-{page:03}</strong></div></a></div><a rel=next href='?page={}'>Next</a>",
                req.url(),
                page + 1
            ))
        },
        || assert!(private_works("javdb", "test", "").is_err()),
    );
}

#[test]
fn wiki_person_search_and_credits_require_correct_claims() {
    let claim = |key: &str| json!([{"mainsnak":{"datavalue":{"value":{"id":key}}}}]);
    let data = json!({"entities":{
        "Q1":{"id":"Q1","labels":{"en":{"value":"Demo"}},"claims":{"P31":claim("Q5")}},
        "Q2":{"id":"Q2","labels":{"en":{"value":"Film"}},"claims":{"P31":claim("Q11424"),"P57":claim("Q1"),"P161":claim("Q7")}},
        "Q3":{"id":"Q3","claims":{"P161":claim("Q1")}}
    }});
    with_env(
        &[("TMDB_API_KEY", ""), ("MYMEDIA_METADATA_URL", "")],
        || {
            with_http(
                move |req| {
                    if req
                        .url()
                        .query_pairs()
                        .any(|(k, v)| k == "action" && v == "query")
                    {
                        reply(
                            json!({"query":{"search":[{"title":"Q1"},{"title":"Q2"},{"title":"Q3"}]}}),
                        )
                    } else {
                        reply(data.clone())
                    }
                },
                || {
                    assert_eq!(
                        search(crate::gateways::sources(), "movie", "Demo").unwrap(),
                        json!([{"ref":"wikidata:Q1","name":"Demo","hint":""}])
                    );
                    let mut rule = json!({"kind":"movie","role":"actor","ref":"wikidata:Q1"});
                    assert!(credits(&rule, false).unwrap().is_empty());
                    rule["role"] = json!("director");
                    assert_eq!(credits(&rule, false).unwrap()[0]["title"], "Film");
                },
            )
        },
    );
}

#[test]
fn tvmaze_only_confirms_regular_appearances_and_unambiguous_single_seasons() {
    let show = |n: u8| json!({"show":{"href":format!("https://api.tvmaze.com/shows/{n}")}});
    let cast = json!([{}, {"self":true},{"_links":show(8),"_embedded":{"show":{"id":9}}},
        {"_links":show(1),"_embedded":{"show":{"id":1}}},
        {"_links":show(2),"_embedded":{"show":{"id":2}}},
        {"_links":show(3),"_embedded":{"show":{"id":3}}}]);
    let guest = json!([{"_embedded":{"episode":{"type":"special","season":1,"_links":show(4)}}},
        {"_embedded":{"episode":{"type":"regular","season":2,"_links":show(2)}}},
        {"_embedded":{"episode":{"type":"regular","season":2,"_links":show(5)}}}]);
    with_env(
        &[("TMDB_API_KEY", ""), ("MYMEDIA_METADATA_URL", "")],
        || {
            with_http(
                move |req| {
                    reply(match req.url().path() {
                        "/search/people" => {
                            json!([{"person":{"id":1,"name":"Demo","birthday":"2000-01-01","country":{"name":"UK"}}},{"person":{"id":0}},{"person":{"id":2}}])
                        }
                        "/people/1/castcredits" => cast.clone(),
                        "/people/1/guestcastcredits" => guest.clone(),
                        "/shows/1" => {
                            json!({"id":1,"type":"Scripted","premiered":"2021","_embedded":{"seasons":[{"number":1}]}})
                        }
                        "/shows/2" => {
                            json!({"id":2,"type":"Animation","premiered":"2022","_embedded":{"seasons":[{"number":0},{"number":1},{"number":2}]}})
                        }
                        "/shows/3" => json!({"id":3,"type":"Reality"}),
                        "/shows/5" => {
                            json!({"id":5,"type":"Scripted","_embedded":{"seasons":[{"number":1}]}})
                        }
                        path => panic!("unexpected path {path}"),
                    })
                },
                || {
                    assert_eq!(
                        search(crate::gateways::sources(), "series", "Demo").unwrap(),
                        json!([{"ref":"tvmaze:1","name":"Demo","hint":"UK · 2000-01-01"}])
                    );
                    let works = credits(&json!({"kind":"series","ref":"tvmaze:1"}), false).unwrap();
                    assert_eq!(
                        works.iter().map(marker).collect::<Vec<_>>(),
                        ["tvmaze:2:2", "tvmaze:1:1"]
                    );
                },
            )
        },
    );
}

#[test]
fn tmdb_hides_adult_results_and_sorts_verified_cast_or_director_credits() {
    let rule = json!({"kind":"movie","ref":"tmdb:1","role":"actor"});
    for bad in [
        json!({"id":2}),
        json!({"id":1,"adult":true}),
        json!({"id":1,"movie_credits":{"id":2}}),
    ] {
        with_http(
            move |_| reply(bad.clone()),
            || assert!(credits(&rule, false).is_err()),
        );
    }
    with_env(&[("TMDB_API_KEY", "test")], || {
        with_http(
            |req| {
                reply(match req.url().path() {
                    "/3/search/person" => {
                        json!({"results":[{"id":1,"name":"Demo","known_for":[{"title":"One"},{"name":"Two"},{"adult":true}]},{"id":2,"name":"Other","adult":true}]})
                    }
                    "/3/person/1" => {
                        json!({"id":1,"movie_credits":{"id":1,"cast":[{"id":1,"release_date":"2020"},{"id":2,"release_date":"2024"},{"adult":true},{"character":"Self"},{"character":"Archive footage"}],"crew":[{"id":3,"job":"Director"},{"job":"Writer"}]}})
                    }
                    path => panic!("unexpected path {path}"),
                })
            },
            || {
                assert_eq!(
                    search(crate::gateways::sources(), "movie", "Demo").unwrap(),
                    json!([{"name":"Demo","ref":"tmdb:1","hint":"One、Two"}])
                );
                assert_eq!(
                    credits(&rule, false)
                        .unwrap()
                        .iter()
                        .map(marker)
                        .collect::<Vec<_>>(),
                    ["tmdb:2:1", "tmdb:1:1"]
                );
                assert_eq!(
                    credits(
                        &json!({"role":"director","kind":"movie","ref":"tmdb:1"}),
                        false
                    )
                    .unwrap()[0]["ref"],
                    "tmdb:3"
                );
            },
        )
    });
}

#[test]
fn tmdb_series_requires_matching_cast_credit_and_show() {
    let key = "a".repeat(24);
    let rule = json!({"kind":"series","role":"actor","ref":"tmdb:1"});
    let credit = json!({"id":key,"person":{"id":1},"media_type":"tv","credit_type":"cast","media":{"id":2,"seasons":[{"season_number":2}]},"episodes":[{"season_number":1,"show_id":2},{"show_id":3},{"episode_type":"special"}]});
    for patch in [
        json!({"id":"wrong"}),
        json!({"person":{"id":8}}),
        json!({"media":{"id":7}}),
        json!({"media_type":"movie"}),
        json!({"credit_type":"crew"}),
        json!({}),
    ] {
        let mut row = credit.clone();
        merge(&mut row, patch.clone());
        let data = json!({"id":1,"tv_credits":{"cast":[{"id":2,"credit_id":key,"genre_ids":[1],"first_air_date":"2021"},{"id":3,"credit_id":key,"genre_ids":[10764]},{}]}});
        with_http(
            move |req| {
                if req.url().path() == "/3/person/1" {
                    reply(data.clone())
                } else {
                    reply(row.clone())
                }
            },
            || {
                let result = credits(&rule, false);
                if patch == json!({}) {
                    assert_eq!(
                        result.unwrap().iter().map(marker).collect::<Vec<_>>(),
                        ["tmdb:2:2", "tmdb:2:1"]
                    );
                } else {
                    assert_eq!(result.unwrap_err(), "TMDB 演出资料不匹配");
                }
            },
        );
    }
}

fn work(code: &str) -> Value {
    json!({"kind":"av","title":code,"ref":format!("av:{code}"),"enabled":true,"season":1})
}

#[test]
fn collects_distinct_valid_works_and_keeps_excluded_codes_in_baseline() {
    let mut row = work("DEMO-101");
    row["releaseDate"] = json!("2099-06-01");
    let fc2 = work("FC2-PPV-123");
    let (shows, seen) = collect_works(
        vec![
            row.clone(),
            row,
            work("invalid"),
            json!({"kind":"movie"}),
            fc2.clone(),
        ],
        &json!({"kind":"av"}),
        "works",
        true,
    );
    assert_eq!(shows.len(), 1);
    assert_eq!(shows[0]["upcoming"], true);
    assert_eq!(seen.len(), 2);
    assert!(seen.contains(&marker(&fc2)));
    let (shows, _) = collect_works(
        vec![fc2],
        &json!({"kind":"av","includeFC2":true}),
        "follow",
        true,
    );
    assert_eq!(shows[0]["title"], "FC2-PPV-123");
}

#[test]
fn rejects_missing_rules_private_access_and_unsupported_roles() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir, false, false);
    Arc::make_mut(&mut *app.state.write().unwrap()).data["people"]["p"] =
        json!({"kind":"av","role":"actress"});
    for req in [
        json!({"op":"refresh","key":"missing"}),
        json!({"op":"unfollow","key":"p"}),
        json!({"op":"search","kind":"av","role":"actress"}),
        json!({"op":"search","kind":"series","role":"director"}),
        json!({"op":"bad","kind":"movie","role":"actor"}),
        json!({"op":"works","kind":"movie","role":"actor","ref":"bad"}),
    ] {
        assert!(command(&app, &req, false).is_err());
    }
    with_http(
        |_| reply(json!({"id":1})),
        || {
            let request =
                json!({"op":"follow","kind":"movie","role":"actor","ref":"tmdb:1","name":"Demo"});
            assert_eq!(
                command(&app, &request, false).unwrap_err(),
                "暂无可确认的相关作品"
            );
        },
    );
}

#[test]
fn follow_marks_back_catalogue_and_refresh_adds_only_new_works() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir, false, true);
    with_env(&[("MYMEDIA_TEST_GATEWAY", "1")], || {
        let mut request = json!({"op":"search","kind":"movie","role":"actor","q":"Demo"});
        let person = command(&app, &request, false).unwrap()[0].clone();
        merge(&mut request, person);
        request["op"] = json!("works");
        assert_eq!(rows(&command(&app, &request, false).unwrap()).len(), 1);
        request["op"] = json!("follow");
        command(&app, &request, false).unwrap();
        let key = entries(&app.read()["people"]).next().unwrap().0.to_owned();
        assert!(command(&app, &request, false).is_err());
        request["role"] = json!("director");
        command(&app, &request, false).unwrap();
        request["ref"] = json!("wikidata:Q2");
        command(&app, &request, false).unwrap();
        command(
            &app,
            &json!({"op":"follow","kind":"series","role":"actor","name":"Demo","ref":"tvmaze:2"}),
            false,
        )
        .unwrap();
        let refresh = json!({"op":"refresh","key":key});
        Arc::make_mut(&mut *app.state.write().unwrap()).data["live"] = json!(false);
        command(&app, &refresh, true).unwrap();
        assert_eq!(app.read()["shows"], json!({}));
        Arc::make_mut(&mut *app.state.write().unwrap()).data["live"] = json!(true);
        command(&app, &refresh, true).unwrap();
        command(&app, &refresh, false).unwrap();
        assert_eq!(app.read()["people"][&key]["added"], 1);
        assert_eq!(entries(&app.read()["shows"]).count(), 1);
        assert!(command(&app, &json!({"op":"toggle","key":key}), false).is_err());
        command(
            &app,
            &json!({"op":"toggle","key":key,"enabled":false}),
            false,
        )
        .unwrap();
        assert!(command(&app, &refresh, false).is_err());
        command(&app, &json!({"op":"unfollow","key":key}), false).unwrap();
        assert!(app.read()["people"][&key].is_null());
    });
}

#[test]
fn stale_provider_response_cannot_resurrect_a_rule_and_failure_is_recorded() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir, false, true);
    let refresh = json!({"op":"refresh","key":"p"});
    let rule = json!({"kind":"movie","role":"actor","ref":"tmdb:1","enabled":true});
    Arc::make_mut(&mut *app.state.write().unwrap()).data["people"]["p"] = rule;
    let concurrent = app.clone();
    with_http(
        move |_| {
            Arc::make_mut(&mut *concurrent.state.write().unwrap()).data["people"] = json!({});
            reply(json!({"id":1}))
        },
        || command(&app, &refresh, false).unwrap(),
    );
    assert!(app.read()["people"]["p"].is_null());
    for (kind, role, error) in [
        ("movie", "actor", "无效的人物编号，请重新搜索"),
        ("av", "actress", "私密人物来源暂不可用或需验证"),
    ] {
        Arc::make_mut(&mut *app.state.write().unwrap()).data["people"]["p"] = json!({"kind":kind,"role":role,"ref":"bad","enabled":true,"_pending":{"pending":work("DEMO-101")}});
        command(&app, &refresh, false).unwrap();
        assert_eq!(app.read()["people"]["p"]["error"], error);
        assert_eq!(
            app.read()["people"]["p"]["_pending"]["pending"],
            work("DEMO-101")
        );
    }
}

#[test]
fn private_refresh_migrates_old_baselines_and_preserves_pending_deadlines() {
    for preview in [false, true] {
        let dir = TempDir::new().unwrap();
        let app = service(&dir, preview, true);
        let follow =
            json!({"op":"follow","kind":"av","role":"actress","ref":"javdb:one","name":"Demo"});
        with_env(&[("MYMEDIA_TEST_GATEWAY", "1")], || {
            let mut request = follow.clone();
            request["creditFilter"] = json!("unknown");
            assert!(command(&app, &request, false).is_err());
            request["creditFilter"] = json!("solo");
            command(&app, &request, false).unwrap();
            let key = entries(&app.read()["people"]).next().unwrap().0.to_owned();
            let refresh = json!({"op":"refresh","key":key});
            command(&app, &refresh, false).unwrap();
            let mut rule = app.read()["people"][&key].clone();
            if preview {
                assert_eq!(rule["added"], 1);
                return;
            }
            let new = marker(&work("DEMO-102"));
            let old = marker(&work("DEMO-101"));
            assert_eq!(rule["_pending"][&new]["ref"], "av:DEMO-102");
            rule["_pending"][&new]["_due"] = json!(9999);
            rule["_pending"]["gone"] = json!({});
            Arc::make_mut(&mut *app.state.write().unwrap()).data["people"][&key] = rule.clone();
            command(&app, &refresh, false).unwrap();
            let updated = app.read()["people"][&key].clone();
            assert!(updated["_pending"]["gone"].is_null());
            assert_eq!(updated["_pending"][&new]["_due"], 9999);
            rule["_fullCredits"] = json!(false);
            for seen in [json!([new]), json!([])] {
                rule["seen"] = seen.clone();
                Arc::make_mut(&mut *app.state.write().unwrap()).data["people"][&key] = rule.clone();
                command(&app, &refresh, false).unwrap();
                let updated = app.read()["people"][&key].clone();
                assert_eq!(updated["_fullCredits"], true);
                assert_eq!(
                    updated["_pending"][&old].is_object(),
                    !rows(&seen).is_empty()
                );
                assert_eq!(
                    rows(&updated["seen"]).len(),
                    if rows(&seen).is_empty() { 2 } else { 1 }
                );
            }
            request = follow.clone();
            request["ref"] = json!("javdb:two");
            command(&app, &request, false).unwrap();
            let second = entries(&app.read()["people"])
                .find(|(k, _)| **k != key)
                .unwrap()
                .0
                .clone();
            command(&app, &json!({"op":"refresh","key":second}), false).unwrap();
            assert_eq!(app.read()["people"][&second]["added"], 1);
        });
    }
}

#[test]
fn remembers_matching_kinds_across_rules_and_counts_only_successful_insertions() {
    let work = work("DEMO-101");
    let m = marker(&work);
    let mut st = json!({"people":{"a":{"kind":"av","seen":[],"_pending":{&m:work}},"b":{"kind":"movie","seen":[]}},"shows":{}});
    remember(&mut st, &work);
    remember(&mut st, &work);
    assert_eq!(st["people"]["a"]["seen"], json!([m]));
    assert_eq!(st["people"]["a"]["_pending"], json!({}));
    assert_eq!(st["people"]["b"]["seen"], json!([]));
    let mut rule = json!({"seen":[]});
    append(&mut st, &mut rule, work.clone());
    append(&mut st, &mut rule, work.clone());
    assert_eq!(rule["added"], 1);
    let mut other = json!({"seen":[],"added":0});
    append(&mut st, &mut other, work);
    assert_eq!(other["added"], 0);
    assert_eq!(other["seen"], rule["seen"]);
}

#[test]
fn pending_respects_live_flag_visibility_limit_and_retry_time() {
    let rule = json!({"kind":"av","enabled":true,"seen":["00"],"_pending":{"0":{"_due":now()+3600},"00":work("DEMO-100"),"1":work("DEMO-101"),"2":work("DEMO-102"),"3":work("DEMO-103")}});
    let mut st = json!({"live":false,"people":{"a":{"enabled":false},"b":{"enabled":true,"kind":"movie"},"c":rule}});
    assert_eq!(pending(&st, true), json!([]));
    st["live"] = json!(true);
    assert_eq!(pending(&st, false), json!([]));
    assert_eq!(
        pending(&st, true),
        json!([{"rule":"c","kind":"av","ref":"av:DEMO-101"},{"rule":"c","kind":"av","ref":"av:DEMO-102"}])
    );
}

#[test]
fn direct_resolution_only_advances_dates_for_live_enabled_idle_private_shows() {
    let request = json!({"key":"p","ref":"av:DEMO-101","date":"2099-01-01"});
    let base = json!({"live":true,"shows":{"p":work("DEMO-101")}});
    for (field, value) in [
        ("kind", json!("movie")),
        ("enabled", json!(false)),
        ("ref", json!("av:DEMO-102")),
        ("releaseDate", json!("2099-02-01")),
    ] {
        let mut st = base.clone();
        st["shows"]["p"][field] = value;
        let before = st.clone();
        resolve(&mut st, &request, true).unwrap();
        assert_eq!(st, before);
    }
    let mut st = base.clone();
    resolve(&mut st, &request, false).unwrap();
    assert_eq!(st, base);
    st["live"] = json!(false);
    resolve(&mut st, &request, true).unwrap();
    st["live"] = json!(true);
    let mut old = request.clone();
    old["date"] = json!("2001-01-01");
    resolve(&mut st, &old, true).unwrap();
    assert_eq!(st, base);
    st["jobs"]["download"] = json!({"key":"p","n":1});
    resolve(&mut st, &request, true).unwrap();
    assert!(st["shows"]["p"]["releaseDate"].is_null());
    st["jobs"] = json!({});
    resolve(&mut st, &request, true).unwrap();
    assert_eq!(st["shows"]["p"]["releaseDate"], request["date"]);
    assert_eq!(st["status"]["p"], json!({"at":0,"errors":[]}));
}

#[test]
fn rule_resolution_discards_stale_results_retries_unknowns_and_retains_newer_dates() {
    let v = work("DEMO-101");
    let m = marker(&v);
    let base = json!({"live":true,"people":{"p":{"enabled":true,"seen":[],"creditFilter":"solo","_pending":{&m:v}}}});
    let mut request = json!({"rule":"p","ref":v["ref"]});
    for patch in [
        json!({"enabled":false}),
        json!({"_pending":{}}),
        json!({"_pending":{&m:work("DEMO-102")}}),
    ] {
        let mut st = base.clone();
        merge(&mut st["people"]["p"], patch);
        let before = st.clone();
        resolve(&mut st, &request, true).unwrap();
        assert_eq!(st, before);
    }
    for date in [Value::Null, json!("2024-01-01")] {
        let mut st = base.clone();
        request["date"] = date;
        resolve(&mut st, &request, true).unwrap();
        assert!(num(&st["people"]["p"]["_pending"][&m]["_due"]) > now());
    }
    request["solo"] = json!(false);
    let mut st = base.clone();
    resolve(&mut st, &request, true).unwrap();
    assert_eq!(st["people"]["p"]["seen"], json!([m]));
    assert!(st["shows"].is_null());
    for filter in ["all", "solo"] {
        let mut st = base.clone();
        st["people"]["p"]["creditFilter"] = json!(filter);
        st["people"]["p"]["_pending"][&m]["_due"] = json!(100);
        if filter == "solo" {
            request["solo"] = json!(true);
            st["people"]["p"]["_pending"][&m]["releaseDate"] = json!("2025-01-01");
        }
        resolve(&mut st, &request, true).unwrap();
        let show = entries(&st["shows"]).next().unwrap().1;
        assert_eq!(
            s(&show["releaseDate"]),
            if filter == "solo" {
                "2025-01-01"
            } else {
                "2024-01-01"
            }
        );
        assert!(show.get("_due").is_none());
        assert_eq!(st["people"]["p"]["_pending"], json!({}));
    }
}

fn profile_html(url: &str, display: &str, code: &str, extra: &str) -> String {
    format!(
        "<head><link rel=canonical href='{url}'></head><main><div class=entry-content>
        <h1 class=idol-name>{display} - JAV Profile</h1><p><b>JP:</b> 示例甲</p>
        <div class=facetwp-template><div class=card><p class=pcard>
        <a class=cut-text href='/movies/{code}/'>{code}</a></p></div></div>
        {extra}</div></main>"
    )
}

#[test]
fn profile_lookup_validates_aliases_links_and_approved_slug() {
    let url = "https://www.javdatabase.com/idols/test/";
    for invalid in ["-start", "end-", "double--dash"] {
        assert!(
            search(
                crate::gateways::sources(),
                "av",
                &format!("https://www.javdatabase.com/idols/{invalid}/")
            )
            .is_err()
        );
    }
    for invalid in ["123", "a/b", &"x".repeat(97)] {
        assert!(super::profile_name(invalid).is_err());
    }
    for body in [
        profile_html(url, "123", "DEMO-101", ""),
        profile_html(url, "Demo", "DEMO-101", "").replace("示例甲", "https://example.invalid"),
        profile_html(url, "Demo", "DEMO-101", "<p><b>JP:</b> 示例乙</p>"),
        format!("<link rel=canonical href='{url}'>"),
        profile_html(url, "Demo", "DEMO-101", "").replace("/movies/DEMO-101/", "/movies/DEMO-201/"),
    ] {
        with_http(
            move |_| html(body.clone()),
            || assert!(private_works("javdatabase", "test", "Demo").is_err()),
        );
    }
    with_http(
        move |_| html(profile_html(url, "Demo", "DEMO-101", "")),
        || {
            assert_eq!(
                search(crate::gateways::sources(), "av", url.trim_end_matches('/')).unwrap(),
                json!([{"ref":"javdatabase:test","name":"示例甲","hint":"JavDatabase · Demo"}])
            );
            assert!(private_works("javdatabase", "test", "ＤＥＭＯ").is_ok());
        },
    );
}

#[test]
fn private_profile_pins_aliases_across_pages_and_rejects_reused_identifiers() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir, false, true);
    let follow = json!({"op":"follow","name":"示例甲","kind":"av","role":"actress","ref":"javdatabase:test"});
    with_http(
        |req| {
            if req.url().query().is_none() {
                html(profile_html(
                    req.url().as_str(),
                    "Demo",
                    "DEMO-101",
                    "<div class=pagination><a class=page-link href='?ipage=2'>Next</a></div>",
                ))
            } else {
                assert_eq!(req.url().query(), Some("ipage=2"));
                html(profile_html(req.url().as_str(), "Demo", "DEMO-102", ""))
            }
        },
        || command(&app, &follow, false).unwrap(),
    );
    let st = app.read();
    let (key, rule) = entries(&st["people"]).next().unwrap();
    assert_eq!(rows(&rule["_profile"]).len(), 2);
    assert_eq!(rows(&rule["seen"]).len(), 2);
    assert!(!rule.to_string().contains("Demo"));
    let refresh = json!({"op":"refresh","key":key});
    with_http(
        |req| html(profile_html(req.url().as_str(), "Other", "DEMO-103", "")),
        || command(&app, &refresh, false).unwrap(),
    );
    assert_eq!(app.read()["people"][key]["error"], super::PRIVATE_ERROR);
    assert_eq!(app.read()["shows"], json!({}));
    assert_eq!(app.read()["people"][key]["_profile"], rule["_profile"]);
    crate::remove(
        &mut Arc::make_mut(&mut *app.state.write().unwrap()).data["people"][key],
        "_profile",
    );
    with_http(
        |req| html(profile_html(req.url().as_str(), "demo", "DEMO-103", "")),
        || command(&app, &refresh, false).unwrap(),
    );
    let current = app.read();
    assert_eq!(current["people"][key]["_profile"], rule["_profile"]);
    assert_eq!(current["people"][key]["added"], 1);
    assert_eq!(
        entries(&current["shows"]).next().unwrap().1["ref"],
        "av:DEMO-103"
    );
}
