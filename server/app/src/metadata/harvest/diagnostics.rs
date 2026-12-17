use serde_json::Value;
pub(super) fn warn(event: &str, details: Value) {
    tracing::warn!(event,%details,"元数据请求失败");
}
pub(super) fn http_reason(e: &reqwest::Error) -> &'static str {
    if e.is_timeout() { "timeout" } else { "network" }
}
