use crate::network::{bytes, client};
use crate::{Result, var};

pub(crate) fn enabled() -> bool {
    #[cfg(test)]
    {
        !var("WEBHOOK").is_empty()
    }
    #[cfg(not(test))]
    {
        mymedia_peers::enabled("MYMEDIA_WEBHOOK_ENABLED")
    }
}

pub fn notify(message: &str) -> Result<()> {
    #[cfg(test)]
    let req = {
        let req = client().post(var("WEBHOOK"));
        let auth = var("WEBHOOK_AUTHORIZATION");
        if auth.is_empty() {
            req
        } else {
            req.header("Authorization", auth)
        }
    };
    #[cfg(not(test))]
    let req = {
        let (url, token) = mymedia_peers::integration("webhook")?;
        client().post(url).bearer_auth(token)
    };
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
