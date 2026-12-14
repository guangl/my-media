use super::{kind, provider, valid_id};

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
