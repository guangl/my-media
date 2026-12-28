//! Only the host knows which peer services are enabled and owns their credentials.
use crate::{Result, var};
use mymedia_subscriptions::{
    Sources,
    network::{client, read},
};
use reqwest::{Url, blocking::RequestBuilder};
use serde_json::{Value, json};

pub(crate) fn sources() -> Sources {
    let enabled = !var("MYMEDIA_METADATA_URL").is_empty();
    Sources {
        metadata: enabled.then_some(remote),
        tmdb: enabled && var("MYMEDIA_METADATA_TMDB") == "1",
        translate: (!var("MYMEDIA_TRANSLATION_URL").is_empty()).then_some(translate),
    }
}

fn rpc(base: &str, token: &str, method: &str) -> Option<RequestBuilder> {
    let url = Url::parse(base).ok()?;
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
