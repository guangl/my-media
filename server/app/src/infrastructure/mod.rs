use axum::http::{HeaderMap, header};
use mymedia_peers::internal;
use std::net::{IpAddr, Ipv4Addr};
use tokio::net::lookup_host;

pub(crate) mod cache;
pub(crate) mod db;
pub(crate) mod leases;
pub(crate) mod resources;
pub(crate) mod rpc;
pub(crate) mod services;
pub(crate) mod telemetry;
pub(crate) mod translation_client;

fn valid_storage_host(host: &str) -> bool {
    match host.parse::<IpAddr>() {
        Ok(ip) => internal(ip),
        Err(_) => {
            !host.is_empty()
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        }
    }
}

// Resolve at connection time, including after a storage container restarts.
// Drivers receive only the selected numeric address, never an unchecked fallback.
async fn storage_ip(host: &str) -> Option<IpAddr> {
    if !valid_storage_host(host) {
        return None;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Some(ip);
    }
    if host.eq_ignore_ascii_case("localhost") {
        return Some(Ipv4Addr::LOCALHOST.into());
    }
    let mut addresses = lookup_host((host, 0)).await.ok()?.map(|addr| addr.ip());
    let first = addresses.next().filter(|ip| internal(*ip))?;
    addresses.all(internal).then_some(first)
}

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
