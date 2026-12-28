use super::{remote, sources};
use crate::support::{reply, with_env, with_http};
use serde_json::{Value, json};

#[test]
fn validates_metadata_origin_before_authorizing() {
    let check = || {
        assert_eq!(
            remote("search", &Value::Null),
            Err("请检查元数据服务地址和令牌")
        )
    };
    check();
    assert!(remote("unknown", &Value::Null).is_err());
    with_env(
        &[
            ("MYMEDIA_METADATA_TOKEN", "demo"),
            ("MYMEDIA_METADATA_URL", "https://fixture.invalid"),
        ],
        || {
            for envelope in [json!({}), json!({"resultJson":"invalid"})] {
                with_http(
                    move |_| reply(envelope.clone()),
                    || assert_eq!(remote("search", &Value::Null), Err("元数据响应无效")),
                );
            }
        },
    );
    for url in [
        "ftp://host",
        "https://user@host",
        "https://:pass@host",
        "https://host/path",
        "https://host/?x",
        "https://host/#x",
    ] {
        with_env(
            &[
                ("MYMEDIA_METADATA_TOKEN", "demo"),
                ("MYMEDIA_METADATA_URL", url),
            ],
            check,
        );
    }
}

#[test]
fn localization_deduplicates_and_validates_translations() {
    mymedia_subscriptions::anime::tests::localization_deduplicates_and_validates_translations(
        sources,
    )
}

#[test]
fn localization_preserves_first_title_on_missing_config_or_failed_batch() {
    mymedia_subscriptions::anime::tests::localization_preserves_first_title_on_missing_config_or_failed_batch(sources)
}

#[test]
fn provider_labels_follow_metadata_configuration() {
    mymedia_subscriptions::catalog::tests::provider_labels_follow_metadata_configuration(sources)
}

#[test]
fn imdb_lookup_requires_tvmaze_redirect_and_accepts_remote_results() {
    mymedia_subscriptions::catalog::tests::imdb_lookup_requires_tvmaze_redirect_and_accepts_remote_results(sources)
}

#[test]
fn series_alias_resolution_checks_class_ids_title_and_limits_external_lookups() {
    mymedia_subscriptions::catalog::tests::series_alias_resolution_checks_class_ids_title_and_limits_external_lookups(sources)
}

#[test]
fn series_alias_resolution_skips_errors_ambiguous_titles_and_wrong_ids() {
    mymedia_subscriptions::catalog::tests::series_alias_resolution_skips_errors_ambiguous_titles_and_wrong_ids(sources)
}

#[test]
fn remote_video_search_rejects_partial_or_mismatched_results_and_deduplicates() {
    mymedia_subscriptions::catalog::tests::remote_video_search_rejects_partial_or_mismatched_results_and_deduplicates(sources)
}

#[test]
fn remote_search_rejects_bad_ids_and_preserves_films_with_unusable_years() {
    mymedia_subscriptions::catalog::tests::remote_search_rejects_bad_ids_and_preserves_films_with_unusable_years(sources)
}
