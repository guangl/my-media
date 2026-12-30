//! Only the host knows which peer services are enabled and owns their credentials.
use crate::{Result, var};
#[cfg(test)]
use mymedia_subscriptions::network::read;
use mymedia_subscriptions::{Sources, network::client};
#[cfg(test)]
use reqwest::Url;
use reqwest::blocking::RequestBuilder;
use serde_json::{Value, json};

#[cfg(not(test))]
use std::io::Read;

#[cfg(not(test))]
fn read(req: RequestBuilder) -> Result<Value> {
    let response = req.send().map_err(|_| "子服务暂时不可用")?;
    if response.status() == 429 {
        return Err("请求过于频繁，请稍后再试");
    }
    if !response.status().is_success() {
        return Err("子服务请求失败");
    }
    let mut data = Vec::new();
    response
        .take(8388609)
        .read_to_end(&mut data)
        .map_err(|_| "子服务响应不完整")?;
    if data.len() > 8388608 {
        return Err("响应超限");
    }
    serde_json::from_slice(&data).map_err(|_| "子服务返回的资料格式无效")
}

pub(crate) fn sources() -> Sources {
    let enabled = !var("MYMEDIA_METADATA_URL").is_empty();
    Sources {
        metadata: enabled.then_some(remote),
        translate: (!var("MYMEDIA_TRANSLATION_URL").is_empty()).then_some(translate),
    }
}

pub(super) fn rpc(base: &str, token: &str, method: &str) -> Option<RequestBuilder> {
    #[cfg(test)]
    let url = Url::parse(base).ok()?;
    #[cfg(not(test))]
    let url = mymedia_peers::endpoint(base).ok()?;
    if token.is_empty()
        || !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    Some(
        client()
            .post(format!("{url}{method}"))
            .header("connect-protocol-version", "1")
            .bearer_auth(token),
    )
}

fn translate(batch: &[&String]) -> Result<Value> {
    let req = rpc(
        &var("MYMEDIA_TRANSLATION_URL"),
        &var("MYMEDIA_TRANSLATION_TOKEN"),
        "mymedia.translation.v1.TranslationService/Translate",
    )
    .ok_or("请检查翻译服务地址和令牌")?;
    read(
        req.json(
            &json!({"targetLanguage":"zh-CN","texts":batch,"fields":vec!["title";batch.len()]}),
        ),
    )
}

fn remote(action: &str, b: &Value) -> Result<Value> {
    let (method, body) = match action {
        "search" => ("Search", b.clone()),
        "subscriptions" => (
            "Subscription",
            serde_json::json!({"queryJson":b.to_string()}),
        ),
        "document" => (
            "Document",
            serde_json::json!({"provider":b["provider"],"movie":b["movie"],"language":b["language"],"operationJson":b["operation"].to_string()}),
        ),
        _ => return Err("不支持的元数据方法"),
    };
    let req = rpc(
        &var("MYMEDIA_METADATA_URL"),
        &var("MYMEDIA_METADATA_TOKEN"),
        &format!("mymedia.metadata.v1.MetadataService/{method}"),
    )
    .ok_or("请检查元数据服务地址和令牌")?;
    let envelope = read(req.json(&body))?;
    serde_json::from_str(envelope["resultJson"].as_str().ok_or("元数据响应无效")?)
        .map_err(|_| "元数据响应无效")
}

#[cfg(test)]
#[path = "../tests/unit/gateways/tests.rs"]
mod tests;
