//! Shared input and temporary candidates for metadata and subtitle preparation.
use std::env;

pub(crate) mod cache;

#[derive(Clone)]
pub(crate) struct Work {
    pub(crate) kind: String,
    pub(crate) automatic: bool,
    pub(crate) provider: String,
    pub(crate) id: String,
    pub(crate) season: u64,
    pub(crate) language: String,
    pub(crate) library: String,
    pub(crate) root: String,
}
pub(crate) fn enabled() -> bool {
    env::var("MYMEDIA_SUBSCRIPTION_PREFETCH").as_deref() == Ok("1")
}
