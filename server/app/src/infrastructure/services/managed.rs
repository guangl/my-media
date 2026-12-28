//! Public inventory of environment-managed connections. Never expose URLs or credentials.
use super::{torrents, valkey};
use crate::mymedia::v1::ServiceConfig;
use metadata_providers::api::credential_sources;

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
            "subscriptions",
            "MYMEDIA_SUBSCRIPTIONS_URL",
            Some("MYMEDIA_SUBSCRIPTIONS_TOKEN"),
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
            "MYMEDIA_METADATA_TRANSLATION_URL",
            Some("MYMEDIA_METADATA_TRANSLATION_TOKEN"),
        ),
        ("release", "MYMEDIA_RELEASE_URL", None),
        ("inspector", "MYMEDIA_INSPECTOR_URL", None),
        ("organizer", "MYMEDIA_ORGANIZER_URL", None),
        ("subtitles", "MYMEDIA_SUBTITLES_URL", None),
        (
            "apprise",
            "MYMEDIA_APPRISE_URL",
            Some("MYMEDIA_APPRISE_KEY"),
        ),
    ]
    .into_iter()
    .filter_map(|(name, address, token)| {
        setting(address)?;
        Some(summary(
            name,
            token.is_some_and(|key| setting(key).is_some()),
        ))
    })
}

pub(crate) fn managed_services() -> impl Iterator<Item = ServiceConfig> {
    credential_sources()
        .filter_map(|source| source.managed_key().map(|_| summary(source.code(), true)))
        .chain(torrents::managed_secret().map(|has_secret| summary(torrents::NAME, has_secret)))
        .chain(valkey::managed_secret().map(|has_secret| summary(valkey::NAME, has_secret)))
        .chain(dependencies())
}
