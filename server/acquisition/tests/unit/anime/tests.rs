use super::metadata;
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
fn show() -> Value {
    model::build(
        &json!({"kind":"anime","title":"第一部","bgm":1}),
        false,
        false,
    )
    .unwrap()
}
#[test]
fn metadata_skips_fresh_completed_and_unidentified_shows() {
    let mut info = json!({});
    for mut item in [json!({}), json!({"bgm":1,"automatic":true,"total":12})] {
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
