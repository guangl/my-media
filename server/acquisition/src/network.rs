//! Download operations and notifications are executed by the integration service.
use crate::Result;
#[cfg(not(test))]
pub use mymedia_peers::adapter::send_blocking as send;
#[cfg(test)]
pub use mymedia_subscriptions::network::send;
pub use mymedia_subscriptions::network::{builder, client};
use reqwest::blocking::RequestBuilder;
use serde_json::Value;
use std::io::Read;

#[cfg(test)]
#[path = "../tests/unit/network/tests.rs"]
mod tests;

pub fn bytes(req: RequestBuilder) -> Result<Vec<u8>> {
    let mut res = send(req)?;
    if !res.status().is_success() {
        return Err("集成请求失败");
    }
    bounded(&mut res)
}

fn bounded(res: &mut dyn Read) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    res.take(8388609)
        .read_to_end(&mut data)
        .map_err(|_| "集成响应不完整")?;
    if data.len() > 8388608 {
        return Err("响应超限");
    }
    Ok(data)
}
pub fn read(req: RequestBuilder) -> Result<Value> {
    serde_json::from_slice(&bytes(req)?).map_err(|_| "无效的集成响应")
}
pub fn text(req: RequestBuilder) -> Result<String> {
    String::from_utf8(bytes(req)?).map_err(|_| "无效的集成响应")
}
