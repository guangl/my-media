use super::{can_probe, torrents, valkey};
use metadata_providers::api::credential_sources;

#[test]
fn recognizes_only_current_connection_adapters() {
    for source in credential_sources() {
        assert!(can_probe(source.code()));
    }
    assert!(can_probe("qbittorrent") && can_probe("valkey"));
    for name in [
        "redis",
        "sublarr",
        "ani-rss",
        "metadata",
        "translation",
        "unknown",
    ] {
        assert!(!can_probe(name));
    }
}

#[test]
fn valkey_requires_its_own_scheme_and_a_valid_database() {
    for address in [
        "valkey://host",
        "valkey://host:6379/",
        "valkey://user:pass@host:6379/2",
    ] {
        assert_eq!(valkey::parse(address).unwrap().as_str(), address);
    }
    for address in [
        "redis://host/0",
        "http://host",
        "valkey:///1",
        "valkey://host:0",
        "valkey://host/1/2",
        "valkey://host/-2",
        "valkey://host/0?x",
        "valkey://host/#x",
    ] {
        assert!(valkey::parse(address).is_err(), "{address}");
    }
}

#[test]
fn downloader_accepts_an_http_root_without_embedded_credentials() {
    assert_eq!(
        torrents::validate(" https://host/qbt/ ").unwrap(),
        "https://host/qbt"
    );
    for address in [
        "valkey://host",
        "http://user:pass@host",
        "https://host/?x",
        "https://host/#x",
    ] {
        assert!(torrents::validate(address).is_err());
    }
}
