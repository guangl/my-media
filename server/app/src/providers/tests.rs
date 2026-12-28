use super::{provider, valid_artwork as valid, valid_id};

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
fn restricts_provider_paths_to_known_sizes_and_images() {
    assert!(valid("w1280", "Ab-1_2.jpg"));
    assert!(!valid("..", "a.jpg"));
    for path in [
        "../a.jpg",
        "demo.jpg?token=1",
        "a.svg",
        "a/b.jpg",
        "a%2fb.png",
    ] {
        assert!(!valid("w500", path));
    }
}
