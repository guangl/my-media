//! Public inventory of environment-managed connections. Never expose URLs or credentials.
use super::{torrents, valkey};
use crate::mymedia::v1::ServiceConfig;

pub(super) fn setting(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

fn summary(name: &str, has_secret: bool) -> ServiceConfig {
    ServiceConfig {
        provider: name.into(),
        has_secret,
        ..Default::default()
    }
}

// These dependencies have no editable service record or generic connection test.
fn dependencies() -> impl Iterator<Item = ServiceConfig> {
    [
        (
            "metadata",
            "MYMEDIA_METADATA_URL",
            Some("MYMEDIA_METADATA_TOKEN"),
        ),
        (
            "translation",
            "MYMEDIA_TRANSLATION_URL",
            Some("MYMEDIA_TRANSLATION_TOKEN"),
        ),
        (
            "translation-fallback",
            "MYMEDIA_TRANSLATION_FALLBACK_URL",
            Some("MYMEDIA_TRANSLATION_FALLBACK_TOKEN"),
        ),
        (
            "metadata-translation",
            "MYMEDIA_METADATA_TRANSLATION_ENABLED",
            Some("MYMEDIA_INTEGRATIONS_TOKEN"),
        ),
        (
            "release",
            "MYMEDIA_RELEASE_ENABLED",
            Some("MYMEDIA_INTEGRATIONS_TOKEN"),
        ),
        (
            "discovery",
            "MYMEDIA_DISCOVERY_URL",
            Some("MYMEDIA_DISCOVERY_TOKEN"),
        ),
        (
            "integrations",
            "MYMEDIA_INTEGRATIONS_URL",
            Some("MYMEDIA_INTEGRATIONS_TOKEN"),
        ),
        ("inspector", "MYMEDIA_INSPECTOR_URL", None),
        ("organizer", "MYMEDIA_ORGANIZER_URL", None),
        (
            "subtitles",
            "MYMEDIA_SUBTITLES_URL",
            Some("MYMEDIA_SUBTITLES_TOKEN"),
        ),
        (
            "apprise",
            "MYMEDIA_APPRISE_ENABLED",
            Some("MYMEDIA_INTEGRATIONS_TOKEN"),
        ),
    ]
    .into_iter()
    .filter_map(|(name, address, token)| {
        if address.ends_with("_ENABLED") && !mymedia_peers::enabled(address) {
            return None;
        }
        setting(address)?;
        Some(summary(
            name,
            token.is_some_and(|key| setting(key).is_some()),
        ))
    })
}

pub(crate) fn managed_services() -> impl Iterator<Item = ServiceConfig> {
    torrents::managed_secret()
        .map(|has_secret| summary(torrents::NAME, has_secret))
        .into_iter()
        .chain(valkey::managed_secret().map(|has_secret| summary(valkey::NAME, has_secret)))
        .chain(dependencies())
}
