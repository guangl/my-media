//! One destination policy for the pool, setup probes, LISTEN and COPY.
use crate::infrastructure::storage_ip;
use diesel::{ConnectionResult, result::ConnectionError};
use diesel_async::AsyncPgConnection;
use mymedia_peers::internal;
use tokio_postgres::{Config, NoTls, config::Host};

fn invalid() -> ConnectionError {
    ConnectionError::BadConnection("PostgreSQL 连接配置无效或目标不在内网".into())
}

pub(super) async fn pinned(url: &str) -> ConnectionResult<Config> {
    let mut config = url.parse::<Config>().map_err(|_| invalid())?;
    let hosts = config.get_hosts();
    let addresses = config.get_hostaddrs();
    // The driver always dials hostaddr when present, even alongside a Unix path.
    if !addresses.is_empty() {
        if (!hosts.is_empty() && hosts.len() != addresses.len())
            || !addresses.iter().copied().all(internal)
        {
            return Err(invalid());
        }
        return Ok(config);
    }
    if hosts.is_empty() {
        return Err(invalid());
    }
    let mut pinned = Vec::new();
    for host in hosts {
        if let Host::Tcp(name) = host {
            pinned.push(storage_ip(name).await.ok_or_else(invalid)?);
        }
    }
    // Postgres pairs hosts and numeric addresses by position. Unix-only
    // configurations need no addresses. Never let a mixed list bypass pinning.
    if !pinned.is_empty() && pinned.len() != hosts.len() {
        return Err(invalid());
    }
    for address in pinned {
        config.hostaddr(address);
    }
    Ok(config)
}

pub(super) async fn establish(url: &str) -> ConnectionResult<AsyncPgConnection> {
    let (client, connection) = pinned(url)
        .await?
        .connect(NoTls)
        .await
        .map_err(|_| invalid())?;
    AsyncPgConnection::try_from_client_and_connection(client, connection).await
}
