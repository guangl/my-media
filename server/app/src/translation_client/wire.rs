//! Wire format for POST /translate. Only text and its linguistic context cross this boundary.
use super::Failure;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

#[derive(Default, Deserialize, Serialize)]
pub(crate) struct Request {
    pub(crate) target_language: String,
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

/// Some metadata providers use null to leave an individual field untranslated.
#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct Reply<T = String> {
    pub(crate) translations: Vec<T>,
    #[serde(default)]
    pub(crate) proofread: bool,
}

impl<T: DeserializeOwned> Reply<T> {
    pub(super) fn decode(bytes: &[u8], request: &Request) -> Result<Self, Failure> {
        let result: Self = serde_json::from_slice(bytes).map_err(|_| {
            Failure::local(
                "invalid_json",
                "翻译服务返回格式无效。请检查返回的 JSON 是否包含 translations 译文数组",
            )
        })?;
        if result.translations.len() != request.texts.len() {
            return Err(Failure::local(
                "unexpected_translation_count",
                "翻译服务返回的条数与原文不一致。请检查接口是否逐条返回译文，修正后重试",
            ));
        }
        Ok(result)
    }
}
