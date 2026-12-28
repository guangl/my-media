//! Translation endpoints can be third-party services. Never surface their raw
//! messages, which might include private dialogue, provider keys or URLs.
use crate::infrastructure::rpc::mymedia::translation::v1::TranslationFailure;
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
};
use buffa::Message;
use reqwest::Error;
use serde::Serialize;
use serde_json::Value;
use translation_core::Decision;

#[derive(Debug, Serialize)]
pub(crate) struct Failure {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) status: Option<u16>,
    code: String,
    stage: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    index: Option<u64>,
    pub(crate) message: &'static str,
    pub(crate) retryable: bool,
    #[serde(skip)]
    pub(super) split_batch: bool,
}

// Connect always encodes application error details as Base64 Protobuf, including for JSON calls.
// A malformed detail must never turn a non-retryable response into a retry.
fn rpc_error(data: &Value) -> Option<TranslationFailure> {
    let [detail] = data.get("details")?.as_array()?.as_slice() else {
        return None;
    };
    if detail["type"] != "mymedia.translation.v1.TranslationFailure" {
        return None;
    }
    let raw = detail["value"].as_str()?;
    let bytes = STANDARD_NO_PAD
        .decode(raw)
        .or_else(|_| STANDARD.decode(raw))
        .ok()?;
    TranslationFailure::decode_from_slice(&bytes).ok()
}

impl Failure {
    pub(crate) fn can_repeat(&self) -> bool {
        translation_core::repeat(self.retryable, &self.code)
    }

    pub(crate) fn can_switch(&self) -> bool {
        translation_core::switch(self.retryable, &self.code)
    }

    pub(crate) fn can_split_batch(&self) -> bool {
        // A response truncated at the HTTP error size limit vetoes retry
        // after construction. Never override that decision.
        translation_core::split(self.split_batch, self.status.is_some(), self.retryable)
    }

    pub(super) fn local(code: &str, message: &'static str) -> Self {
        Self {
            status: None,
            code: code.into(),
            stage: "client",
            index: None,
            message,
            retryable: false,
            split_batch: translation_core::local_split(code),
        }
    }

    pub(super) fn transport(error: Error) -> Self {
        if error.is_timeout() {
            Self::local(
                "timeout",
                "翻译请求超时。请检查服务负载与网络，确认原请求是否完成后再重试，避免重复计费",
            )
        } else if error.is_connect() {
            Self::local(
                "connect",
                "无法连接翻译服务。请从片屿所在主机或容器检查服务地址、端口、证书及 /health",
            )
        } else {
            Self::local(
                "interrupted",
                "翻译请求中断。请检查网络和代理日志，确认原请求是否完成后再重试",
            )
        }
    }

    pub(super) fn rpc(status: u16, body: &[u8]) -> Self {
        let data: Value = serde_json::from_slice(body).unwrap_or_default();
        let rpc = rpc_error(&data);
        if let Some((code, message)) =
            translation_core::rejected(status, data["code"].as_str(), rpc.is_some())
        {
            return Self {
                status: Some(status),
                code: code.into(),
                stage: "request",
                message,
                index: None,
                retryable: false,
                split_batch: false,
            };
        }
        let retryable = translation_core::rpc_retry(
            data.get("error").is_some(),
            data.get("retryable").map(|flag| flag == true),
            data.get("details").is_some(),
            rpc.as_ref().map(|p| (p.code.as_str(), p.retryable)),
        );
        let problem = rpc.unwrap_or_default();
        Self::service(
            status,
            &problem.code,
            &problem.stage,
            problem.index.map(u64::from),
            retryable,
            body.trim_ascii().is_empty(),
        )
    }

    pub(super) fn service(
        status: u16,
        code: &str,
        stage: &str,
        index: Option<u64>,
        retryable: bool,
        bare: bool,
    ) -> Self {
        let Decision {
            stage,
            message,
            code,
            retryable,
            split_batch,
            index,
        } = translation_core::classify(status, code, stage, index, retryable, bare);
        Self {
            status: Some(status),
            code: code.into(),
            stage,
            index,
            message,
            retryable,
            split_batch,
        }
    }
}
