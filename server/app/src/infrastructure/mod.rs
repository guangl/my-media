use axum::http::{HeaderMap, header};

pub(crate) mod cache;
pub(crate) mod db;
pub(crate) mod leases;
pub(crate) mod resources;
pub(crate) mod rpc;
pub(crate) mod services;
pub(crate) mod telemetry;
pub(crate) mod translation_client;

pub(crate) fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|coding| {
            let mut parts = coding.split(';').map(str::trim);
            parts.next().is_some_and(|v| v.eq_ignore_ascii_case("gzip"))
                && parts.all(|p| {
                    p.strip_prefix("q=")
                        .and_then(|q| q.parse::<f32>().ok())
                        .is_some_and(|q| q > 0. && q <= 1.)
                })
        })
}
