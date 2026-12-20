use super::source::{listed_link, matches_broadcast};
use super::{kind, provider, tmdb_auth, valid_id};
use reqwest::{Client, header::AUTHORIZATION};
use serde_json::json;

#[test]
fn tmdb_uses_one_authentication_method_per_request() {
    let client = Client::new();
    let get = |secret: &str| {
        tmdb_auth(
            client.get("https://api.themoviedb.org/3/movie/1?language=zh-CN"),
            secret,
        )
        .build()
        .unwrap()
    };
    let key = get(" 0123456789abcdef0123456789ABCDEF ");
    assert_eq!(
        key.url().query(),
        Some("language=zh-CN&api_key=0123456789abcdef0123456789ABCDEF")
    );
    assert!(!key.headers().contains_key(AUTHORIZATION));
    let bearer = get(" read.token.value ");
    assert_eq!(bearer.url().query(), Some("language=zh-CN"));
    assert_eq!(bearer.headers()[AUTHORIZATION], "Bearer read.token.value");
    assert!(bearer.headers()[AUTHORIZATION].is_sensitive());
    assert!(!get("").headers().contains_key(AUTHORIZATION));
}

#[test]
fn accepts_only_supported_providers() {
    for name in ["local", "tmdb", "bangumi", "tvmaze", "wikidata"] {
        assert!(provider(name).is_ok());
    }
    assert!(provider("unknown").is_err());
}

#[test]
fn external_ids_require_positive_numbers_and_provider_specific_prefixes() {
    for id in ["", "0", "-1", "+1", " 1", "18446744073709551616"] {
        assert!(!valid_id("tmdb", id));
    }
    assert!(valid_id("tvmaze", "42"));
    assert!(!valid_id("bangumi", "Q42"));
    assert!(valid_id("wikidata", "Q42"));
    assert!(!valid_id("wikidata", "42"));
    assert!(!valid_id("wikidata", "Q0"));
}

#[test]
fn explicit_media_type_overrides_documentary_inference() {
    assert_eq!(kind("documentary", "", ""), "movie");
    assert_eq!(kind("documentary", "1", ""), "tv");
    assert_eq!(kind("documentary", "1", "movie"), "movie");
}

#[test]
fn broadcast_offset_needs_independent_number_and_matching_ids() {
    let mut ep = json!({"subject_id":7,"id":31,"type":0,"sort":3,"airdate":"2026-10-9\u{200b}"});
    let air = "2026-10-01".parse().unwrap();
    assert!(matches_broadcast(&ep, 7, 31, air, Some(3)));
    assert!(!matches_broadcast(&ep, 7, 31, air, None));
    assert!(!matches_broadcast(&ep, 7, 31, air, Some(4)));
    assert!(!matches_broadcast(&ep, 8, 31, air, Some(3)));
    assert!(!matches_broadcast(&ep, 7, 32, air, Some(3)));
    ep["type"] = json!(1);
    assert!(!matches_broadcast(&ep, 7, 31, air, Some(3)));
    ep["type"] = json!(0);
    ep["airdate"] = json!("2026-10-10");
    assert!(!matches_broadcast(&ep, 7, 31, air, Some(3)));
    ep["airdate"] = json!("2026-10-01\u{200b}");
    assert!(matches_broadcast(&ep, 7, 31, air, None));
}

#[test]
fn batch_requires_one_complete_episode_from_the_expected_subject() {
    let row = json!({"id":22,"subject_id":11,"type":0,"name":"第13話","name_cn":"","desc":""});
    let page = json!({"data":[row]});
    assert_eq!(listed_link(&page, 11, 22), Some(&row));
    assert!(listed_link(&page, 12, 22).is_none());
    assert!(listed_link(&page, 11, 23).is_none());
    assert!(listed_link(&json!({"data":[row,row]}), 11, 22).is_none());
    assert!(
        listed_link(
            &json!({"data":[{"id":22,"subject_id":11,"type":0}]}),
            11,
            22
        )
        .is_none()
    );
}
