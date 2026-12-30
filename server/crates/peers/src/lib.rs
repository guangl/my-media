//! Host HTTP destinations. Resolve a service name once per call and dial the
//! checked address itself, so a second DNS lookup cannot change the destination.
use std::net::{IpAddr, ToSocketAddrs};
use url::{Host, Url};

pub mod adapter;

pub const INVALID: &str = "子服务必须使用内网地址";

pub fn internal(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v) => v.is_loopback() || v.is_private(),
        IpAddr::V6(v) => v.is_loopback() || v.is_unique_local(),
    }
}

pub fn endpoint(raw: &str) -> Result<Url, &'static str> {
    endpoint_with(raw, resolve)
}

fn resolve(name: &str) -> std::io::Result<Vec<IpAddr>> {
    Ok((name, 0).to_socket_addrs()?.map(|s| s.ip()).collect())
}

fn endpoint_with(
    raw: &str,
    lookup: fn(&str) -> std::io::Result<Vec<IpAddr>>,
) -> Result<Url, &'static str> {
    let mut url = Url::parse(raw.trim()).map_err(|_| INVALID)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(INVALID);
    }
    let ip = match url.host() {
        Some(Host::Ipv4(ip)) if internal(ip.into()) => return Ok(url),
        Some(Host::Ipv6(ip)) if internal(ip.into()) => return Ok(url),
        Some(Host::Domain("localhost")) => std::net::Ipv4Addr::LOCALHOST.into(),
        Some(Host::Domain(name)) if url.scheme() == "http" && !name.contains('.') => {
            let mut ips = lookup(name).or(Err(INVALID))?.into_iter();
            let first = ips.next().filter(|ip| internal(*ip)).ok_or(INVALID)?;
            if !ips.all(internal) {
                return Err(INVALID);
            }
            first
        }
        _ => return Err(INVALID),
    };
    url.set_ip_host(ip).map(|()| url).or(Err(INVALID))
}

pub fn enabled(name: &str) -> bool {
    std::env::var(name).as_deref() == Ok("1")
}

pub fn integration(route: &str) -> Result<(String, String), &'static str> {
    let missing = "未配置集成服务地址或令牌";
    let mut url = endpoint(&std::env::var("MYMEDIA_INTEGRATIONS_URL").map_err(|_| missing)?)?;
    let token = std::env::var("MYMEDIA_INTEGRATIONS_TOKEN").map_err(|_| missing)?;
    if token.len() < 16 || !token.bytes().all(|b| b.is_ascii_graphic()) || url.path() != "/" {
        return Err(missing);
    }
    url.path_segments_mut()
        .expect("HTTP URLs have hierarchical paths")
        .push(route);
    Ok((url.into(), token))
}

#[cfg(test)]
#[path = "../../../tests/crates/peers/tests.rs"]
mod tests;
