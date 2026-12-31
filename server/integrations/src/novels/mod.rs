//! The caller supplies a book or chapter URL, never upstream credentials.
use axum::http::StatusCode;
use reqwest::Url;

pub(super) fn target(address: &str, origins: &str) -> Result<Url, StatusCode> {
    let bad = StatusCode::BAD_REQUEST;
    let url = Url::parse(address).map_err(|_| bad)?;
    let origin = url.origin().ascii_serialization();
    if !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || !origins.split(',').any(|s| s.trim() == origin)
    {
        return Err(bad);
    }
    Ok(url)
}
