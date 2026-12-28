//! Wire format for POST /translate. Only text and its linguistic context cross this boundary.
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[cfg(test)]
mod tests;

#[derive(Default, Deserialize, Serialize)]
pub struct Request {
    pub target_language: String,
    pub texts: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub subtitle: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<Context>,
}

#[derive(Default, Deserialize, Serialize)]
pub struct Context {
    #[serde(default)]
    pub previous: Vec<(String, String)>,
    #[serde(default)]
    pub next: Vec<String>,
}

/// Some metadata providers use null to leave an individual field untranslated.
#[derive(Debug, Deserialize, Serialize)]
pub struct Reply<T = String> {
    pub translations: Vec<T>,
    #[serde(default)]
    pub proofread: bool,
}

pub fn same_markup(source: &str, translated: &str) -> bool {
    static MARKUP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)</?(?:i|u|b|font|s|br)\b[^>]*>|\{\\[^}]*\}").unwrap());
    MARKUP
        .find_iter(source)
        .map(|m| m.as_str())
        .eq(MARKUP.find_iter(translated).map(|m| m.as_str()))
}
