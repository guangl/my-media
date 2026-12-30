use super::{can_probe, probe, torrents, valkey};
use metadata_providers::api::credential_sources;
use redis::ConnectionAddr;
use reqwest::Url;

#[tokio::test]
async fn pins_valkey_destinations_without_losing_credentials_or_database() {
    for address in ["valkey://localhost:6391/3", "valkey://[fd00::12]:6391/3"] {
        let target = valkey::pinned(valkey::parse(address).unwrap())
            .await
            .unwrap();
        let ConnectionAddr::Tcp(ip, port) = target.addr() else {
            panic!("expected TCP")
        };
        assert!(matches!(ip.as_str(), "127.0.0.1" | "fd00::12"));
        assert_eq!(*port, 6391);
        assert_eq!(target.redis_settings().db(), 3);
    }
    let target = valkey::pinned(valkey::parse("valkey://media:p%40ss@10.1.2.3/5").unwrap())
        .await
        .unwrap();
    assert_eq!(target.redis_settings().username(), Some("media"));
    assert_eq!(target.redis_settings().password(), Some("p@ss"));
}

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
        "valkey://8.8.8.8/0",
        "valkey://169.254.169.254/0",
        "valkey://[::ffff:8.8.8.8]/0",
        "valkey://service.invalid:6379/0",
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

#[tokio::test]
async fn rejects_unsupported_probes_and_untrusted_storage_destinations() {
    assert!(probe("unknown").await.is_err());
    for url in [
        "redis://8.8.8.8/",
        "unix:///tmp/example.sock",
        "http://localhost/",
    ] {
        assert!(valkey::pinned(Url::parse(url).unwrap()).await.is_err());
    }
}
