use crate::infrastructure::db::{Result, invalid};
use metadata_providers::api::{Backend, Endpoint, Validate};
use metadata_providers::providers::media::MediaProvider;
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

// Check settings without DNS so a peer still starting up can recover later.
pub(crate) fn metadata_configured() -> bool {
    super::managed::setting("MYMEDIA_METADATA_URL").is_some()
        && super::managed::setting("MYMEDIA_METADATA_TOKEN").is_some()
}

pub(crate) fn metadata_endpoint() -> Result<Endpoint> {
    // Refresh pinned container addresses periodically. Never cache a DNS failure.
    static CONFIG: Mutex<Option<(Instant, Endpoint)>> = Mutex::new(None);
    if let Some((at, peer)) = &*CONFIG.lock().unwrap()
        && at.elapsed() < Duration::from_secs(30)
    {
        return Ok(peer.clone());
    }
    let address = std::env::var("MYMEDIA_METADATA_URL").unwrap_or_default();
    if address.trim().is_empty() {
        return Err(invalid("未配置元数据服务"));
    }
    let token = std::env::var("MYMEDIA_METADATA_TOKEN").unwrap_or_default();
    let address = mymedia_peers::endpoint(&address).map_err(invalid)?;
    let peer = Endpoint::new(address.as_str(), &token).map_err(|e| invalid(&e))?;
    *CONFIG.lock().unwrap() = Some((Instant::now(), peer.clone()));
    Ok(peer)
}

pub(super) async fn probe(provider: MediaProvider) -> Result<String> {
    Backend::Remote(metadata_endpoint()?)
        .validate(Validate { provider })
        .await
        .map_err(|_| invalid("元数据服务验证失败，请检查服务连接与来源凭据"))?;
    Ok("接口验证成功".into())
}
