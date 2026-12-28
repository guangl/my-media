//! Public Wikipedia fallbacks. Article links come only from verified providers.
use super::Source;
use crate::db;
use reqwest::{RequestBuilder, header::USER_AGENT};
use serde_json::{Value, json};
use std::time::Duration;

mod chinese;
mod episode;
mod movie;
#[cfg(test)]
mod tests;

fn attribution(revision: u64, anchor: &str, language: &str) -> Value {
    json!({
        "url":format!("https://{language}.wikipedia.org/w/index.php?oldid={revision}#{anchor}"),
        "attribution":"Wikipedia contributors",
        "license":"CC BY-SA 4.0",
        "licenseUrl":"https://creativecommons.org/licenses/by-sa/4.0/",
        "translated":false
    })
}

impl Source {
    pub(in crate::metadata) fn chinese_wikipedia(pool: &db::Db) -> Self {
        Self::configured(
            pool,
            "wikipedia",
            "zh",
            "tv".into(),
            "https://zh.wikipedia.org",
            String::new(),
        )
    }

    pub(in crate::metadata) fn wikipedia(pool: &db::Db) -> Self {
        Self::configured(
            pool,
            "wikipedia",
            "en",
            "tv".into(),
            "https://en.wikipedia.org",
            String::new(),
        )
    }

    fn wikipedia_request(&self) -> RequestBuilder {
        self.get("/w/api.php")
            .header(
                USER_AGENT,
                "MyMedia/0.1 (https://github.com/guangl/my-media)",
            )
            .query(&[("formatversion", "2"), ("format", "json"), ("maxlag", "5")])
            .timeout(Duration::from_secs(3))
    }
}
