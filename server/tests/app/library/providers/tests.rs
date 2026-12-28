use super::provider;

#[test]
fn accepts_only_supported_providers() {
    for name in ["local", "tmdb", "bangumi", "tvmaze", "wikidata"] {
        assert!(provider(name).is_ok());
    }
    assert!(provider("unknown").is_err());
}
