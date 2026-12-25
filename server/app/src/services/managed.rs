use crate::mymedia::v1::{ServiceConfig, ServicesRequest};

pub(super) fn setting(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

pub(crate) fn managed_key(provider: &str) -> Option<String> {
    match provider {
        "tmdb" => setting("MYMEDIA_TMDB_API_KEY"),
        "bangumi" => setting("MYMEDIA_BANGUMI_TOKEN"),
        _ => None,
    }
}

pub(super) fn managed_request(provider: &str) -> Option<ServicesRequest> {
    let mut request = ServicesRequest {
        provider: provider.into(),
        ..Default::default()
    };
    if provider == "qbittorrent" {
        request.endpoint = setting("MYMEDIA_QBITTORRENT_URL")?;
        request.username = setting("MYMEDIA_QBITTORRENT_USERNAME").unwrap_or_default();
        request.secret = std::env::var("MYMEDIA_QBITTORRENT_PASSWORD").unwrap_or_default();
    } else {
        request.secret = managed_key(provider)?;
    }
    Some(request)
}

pub(crate) fn managed_services() -> impl Iterator<Item = ServiceConfig> {
    ["tmdb", "bangumi", "qbittorrent"]
        .into_iter()
        .filter_map(|provider| {
            let request = managed_request(provider)?;
            // An empty endpoint marks a read-only connection without exposing its credentials.
            Some(ServiceConfig {
                provider: request.provider,
                has_secret: !request.secret.is_empty(),
                ..Default::default()
            })
        })
}
