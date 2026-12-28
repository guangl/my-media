//! Translation endpoints can be third-party services. Never surface their raw
//! messages, which might include private dialogue, provider keys or URLs.
use reqwest::Error;
use serde::Serialize;
use serde_json::Value;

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

impl Failure {
    pub(crate) fn can_switch(&self) -> bool {
        self.retryable || self.code == "connect"
    }

    pub(crate) fn can_split_batch(&self) -> bool {
        // A response truncated at the HTTP error size limit vetoes retry
        // after construction. Never override that decision.
        self.split_batch && (self.status.is_none() || self.retryable)
    }

    pub(super) fn local(code: &str, message: &'static str) -> Self {
        Self {
            status: None,
            code: code.into(),
            stage: "client",
            index: None,
            message,
            retryable: false,
            split_batch: code == "unexpected_translation_count",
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

    pub(super) fn http(status: u16, body: &[u8]) -> Self {
        let data: Value = serde_json::from_slice(body).unwrap_or_default();
        let error = &data["error"];
        let stage = match error["stage"].as_str() {
            Some("request") => "request",
            Some("translation") => "translation",
            Some("proofread") => "proofread",
            _ => "service",
        };
        let code = error["code"].as_str().unwrap_or_default();
        let (code, message, transient) = match service_message(code) {
            Some((message, transient)) => (code, message, transient),
            None => ("http", status_message(status), true),
        };
        // An explicit refusal can veto a retry. Untrusted hints cannot force
        // resubmission after authentication, quota or other permanent failures.
        let retryable = transient
            && matches!(status, 429 | 502 | 503)
            && [error, &data].iter().all(|object| {
                object
                    .get("retryable")
                    .is_none_or(|value| value.as_bool() == Some(true))
            });
        // A legacy gateway may return a bare 502. Structured errors must
        // explicitly describe an output defect, never quota or moderation.
        let split_batch = status == 502
            && (body.trim_ascii().is_empty()
                || matches!(
                    code,
                    "output_count"
                        | "output_invalid_json"
                        | "output_invalid_text"
                        | "output_markup"
                ));
        Self {
            status: Some(status),
            code: code.into(),
            stage,
            index: error["index"].as_u64().filter(|index| *index < 24),
            message,
            retryable,
            split_batch,
        }
    }
}

fn service_message(code: &str) -> Option<(&'static str, bool)> {
    let hint = match code {
        "unauthorized" => (status_message(401), false),
        "not_found" => (status_message(404), false),
        "method_not_allowed" => (status_message(405), false),
        "body_too_large" => (
            "翻译请求体超过 100,000 字节。请缩短上下文或减少每批文本量",
            false,
        ),
        "batch_too_large" => (
            "翻译批次过大。请按 UTF-8 拆分原文，每批不超过 48,000 字节",
            false,
        ),
        "unsupported_media_type" => (status_message(415), false),
        "invalid_json" => (
            "翻译服务未收到完整 JSON。请检查接口编码和代理是否截断了请求体",
            false,
        ),
        "invalid_request" => (status_message(400), false),
        "invalid_language" => (
            "翻译目标语言无效。请检查媒体库的语言代码，例如 zh-CN 或 en-US",
            false,
        ),
        "invalid_count" => ("翻译批次条数无效。请按每批 1 至 24 条拆分原文", false),
        "invalid_text" => (
            "翻译原文为空或含空字符。请检查源字幕或元数据并清理无效内容",
            false,
        ),
        "text_too_long" => (
            "翻译原文过长。请将单条字幕或元数据精简到 4000 字以内",
            false,
        ),
        "invalid_fields" => (
            "翻译字段无效。请让字段名逐一对应原文，每个名称不超过 64 字节",
            false,
        ),
        "invalid_context" => (
            "翻译上下文无效。请限制为三对前文和两条后文，每段须非空且不超过 4000 字",
            false,
        ),
        "busy" => (
            "翻译服务正在处理其他批次。请稍后重试，频繁出现时请减少并发任务",
            true,
        ),
        "provider_auth" => (
            "模型服务鉴权失败。请在翻译服务中检查 MYMEDIA_DEEPSEEK_API_KEY 及访问权限并重启",
            false,
        ),
        "provider_quota" => (
            "模型服务额度不足。请检查翻译服务所用账号的余额和配额，恢复后重试",
            false,
        ),
        "provider_model" => (
            "翻译模型不可用。请在翻译服务中核对 MYMEDIA_DEEPSEEK_MODEL 和模型访问权限并重启",
            false,
        ),
        "provider_timeout" => (
            "翻译服务等待模型响应超时。请检查模型服务状态和用量，确认原请求是否完成后再重试",
            false,
        ),
        "provider_unavailable" => (
            "模型服务暂不可用。请检查翻译服务到模型提供方的网络和服务状态后重试",
            true,
        ),
        "provider_rate_limit" => ("模型服务已限流。请降低并发或等待限流解除后重试", true),
        "provider_rejected" => (
            "模型服务拒绝请求。请核对模型参数、输入长度和账号权限后再试",
            false,
        ),
        "provider_content_filtered" => (
            "模型服务拒绝处理这批内容。请检查来源文字或手动提供译文",
            false,
        ),
        "provider_too_large" => ("模型响应过大。请缩短原文或减少每批条数后重试", false),
        "provider_read" => (
            "模型响应读取中断。请检查网络和代理超时设置，核实模型用量后再决定是否重试",
            false,
        ),
        "provider_invalid_json" => (
            "模型服务返回的数据格式无效。请核对模型接口及代理返回值后再试",
            false,
        ),
        "provider_truncated" => ("模型输出被截断。请缩短原文或减少每批条数后重试", false),
        "provider_empty" => ("模型没有返回译文。请核对模型配置与输入内容后重试", false),
        "output_invalid_json" => (
            "模型未按 JSON 格式返回译文。请重试，仍失败时请检查模型的 JSON 输出支持",
            true,
        ),
        "output_count" => (
            "模型返回的译文条目缺失或错位。请重试，仍失败时请减少每批条数",
            true,
        ),
        "output_invalid_text" => (
            "模型译文为空、过长或含非法格式。请检查源文本和字幕分行后重试",
            true,
        ),
        "output_markup" => (
            "模型改动了字幕或原文的格式标签。请核对 HTML 和 ASS 标记后重试",
            true,
        ),
        _ => return None,
    };
    Some(hint)
}

fn status_message(status: u16) -> &'static str {
    match status {
        300..=399 => "翻译服务返回重定向。请配置最终服务地址，避免令牌被转发",
        400 | 422 => "翻译请求格式无效。请核对服务是否兼容 POST /translate 的 JSON 字段及类型",
        401 | 403 => "翻译服务鉴权失败。请核对片屿与翻译服务的访问令牌及代理授权设置，修改后重启",
        404 => "找不到翻译接口。请核对服务根地址和路径前缀，共用地址无需附加 /translate",
        405 => "翻译接口不接受 POST。请检查接口地址和反向代理允许的请求方法",
        413 => "翻译请求过大。请减少每批文本量，并检查代理和翻译服务的请求体上限",
        415 => "翻译服务不接受 JSON 请求。请检查接口和代理的 Content-Type 配置",
        429 => "翻译服务已限流。请减少并发任务，稍后重试",
        502 => "翻译网关请求失败。请检查翻译服务、模型连接和校对日志后重试",
        503 => "翻译服务请求失败（503）。请检查 /health 和服务负载，恢复后重试",
        408 | 504 => "翻译网关超时。请检查代理和模型服务状态，确认原请求是否完成后再重试",
        _ => "翻译服务请求失败。请根据日志中的 HTTP 状态码核对服务地址和代理配置",
    }
}
