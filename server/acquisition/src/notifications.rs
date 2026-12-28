use crate::{Result, var};
use mymedia_subscriptions::network::{bytes, client};

pub fn notify(message: &str) -> Result<()> {
    let mut req = client().post(var("WEBHOOK"));
    let auth = var("WEBHOOK_AUTHORIZATION");
    if !auth.is_empty() {
        req = req.header("Authorization", auth)
    }
    let tag = var("WEBHOOK_TAG");
    let mut payload = serde_json::json!({"title":"订阅服务","body":message});
    if tag.is_empty() {
        payload["text"] = message.into()
    } else {
        if tag.trim().is_empty() || tag.chars().any(char::is_control) {
            return Err("通知分组无效");
        }
        payload["tag"] = tag.into();
        payload["type"] = "info".into()
    }
    bytes(req.json(&payload)).map(|_| ())
}

#[cfg(test)]
#[path = "../tests/unit/notifications/tests.rs"]
mod tests;
