//! JSON adapter for an explicitly configured third-party metadata translator.
use super::{Failure, Reply, Request};
use serde::{
    Deserialize,
    de::{DeserializeOwned, IgnoredAny},
};
use serde_json::Value;

#[derive(Deserialize)]
struct CustomReply<T> {
    translations: Vec<T>,
    #[serde(default)]
    proofread: bool,
    retryable: Option<bool>,
    error: Option<IgnoredAny>,
}

pub(super) fn decode<T: DeserializeOwned>(
    bytes: &[u8],
    request: &Request,
) -> Result<Reply<T>, Failure> {
    let result: CustomReply<T> = serde_json::from_slice(bytes).map_err(|_| {
        Failure::local(
            "invalid_json",
            "翻译服务返回格式无效。请检查返回的 JSON 是否包含 translations 译文数组",
        )
    })?;
    if result.error.is_some() {
        return Err(Failure::local(
            "service_error",
            "翻译服务返回错误，未采用该批译文",
        ));
    }
    Reply {
        translations: result.translations,
        proofread: result.proofread,
        retryable: result.retryable,
    }
    .validate(request)
}

pub(super) fn failure(status: u16, body: &[u8]) -> Failure {
    let data: Value = serde_json::from_slice(body).unwrap_or_default();
    let error = &data["error"];
    let retryable = data.get("details").is_none()
        && [error, &data].iter().all(|object| {
            object
                .get("retryable")
                .is_none_or(|value| value.as_bool() == Some(true))
        });
    Failure::service(
        status,
        error["code"].as_str().unwrap_or_default(),
        error["stage"].as_str().unwrap_or_default(),
        error["index"].as_u64(),
        retryable,
        body.trim_ascii().is_empty(),
    )
}
