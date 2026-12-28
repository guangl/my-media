//! Only text and its linguistic context cross the translation boundary.
use super::Failure;
use crate::infrastructure::rpc::mymedia::translation::v1::{
    Context as RpcContext, Previous, TranslateRequest, TranslateResponse,
};
use buffa::Message;
use serde::{Deserialize, Serialize};

#[derive(Default, Deserialize, Serialize)]
pub(crate) struct Request {
    pub(crate) target_language: String,
    #[serde(skip)]
    pub(crate) retries: Option<u32>,
    pub(crate) texts: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) subtitle: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) fields: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) context: Option<Context>,
}

#[derive(Default, Deserialize, Serialize)]
pub(crate) struct Context {
    #[serde(default)]
    pub(crate) previous: Vec<(String, String)>,
    #[serde(default)]
    pub(crate) next: Vec<String>,
}

impl Request {
    pub(super) fn encode(&self) -> Vec<u8> {
        let context = self.context.as_ref().map(|context| RpcContext {
            previous: context
                .previous
                .iter()
                .map(|(original, translation)| Previous {
                    original: original.clone(),
                    translation: translation.clone(),
                    ..Default::default()
                })
                .collect(),
            next: context.next.clone(),
            ..Default::default()
        });
        TranslateRequest {
            target_language: self.target_language.clone(),
            texts: self.texts.clone(),
            subtitle: self.subtitle,
            fields: self.fields.clone(),
            context: context.into(),
            retries: self.retries,
            ..Default::default()
        }
        .encode_to_vec()
    }
}

/// Some metadata providers use null to leave an individual field untranslated.
#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct Reply<T = String> {
    pub(crate) translations: Vec<T>,
    #[serde(default)]
    pub(crate) proofread: bool,
    #[serde(skip_serializing)]
    pub(crate) retryable: Option<bool>,
}

impl<T: From<String>> Reply<T> {
    pub(super) fn decode_proto(bytes: &[u8], request: &Request) -> Result<Self, Failure> {
        let reply = TranslateResponse::decode_from_slice(bytes).map_err(|_| {
            Failure::local(
                "invalid_protobuf",
                "翻译服务返回了无效的 Protobuf 译文，请检查服务版本和代理配置",
            )
        })?;
        Self {
            translations: reply.translations.into_iter().map(T::from).collect(),
            proofread: reply.proofread,
            retryable: None,
        }
        .validate(request)
    }
}

impl<T> Reply<T> {
    pub(super) fn validate(self, request: &Request) -> Result<Self, Failure> {
        if self.translations.len() != request.texts.len() {
            let mut failure = Failure::local(
                "unexpected_translation_count",
                "翻译服务返回的条数与原文不一致。请检查接口是否逐条返回译文，修正后重试",
            );
            failure.split_batch = self.retryable != Some(false);
            return Err(failure);
        }
        Ok(self)
    }
}
