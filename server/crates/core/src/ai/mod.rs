//! JSON chat completions used by metadata matching and evidence-based completion.
use reqwest::{Client, Url};
use serde_json::{Value, json};
use std::{env, time::Duration};

pub struct Model {
    pub endpoint: Url,
    pub model: String,
    pub api_key: Option<String>,
    pub deepseek_format: bool,
}

impl Model {
    pub fn deepseek() -> Option<Self> {
        let key = setting("MYMEDIA_DEEPSEEK_API_KEY")?;
        let model = Self {
            endpoint: Url::parse("https://api.deepseek.com/chat/completions").unwrap(),
            model: setting("MYMEDIA_DEEPSEEK_MODEL").unwrap_or_else(|| "deepseek-flash".into()),
            api_key: Some(key),
            deepseek_format: true,
        };
        #[cfg(debug_assertions)]
        if let Some(port) =
            setting("MYMEDIA_DEEPSEEK_TEST_PORT").and_then(|v| v.parse::<u16>().ok())
        {
            let mut model = model;
            model.endpoint =
                Url::parse(&format!("http://127.0.0.1:{port}/chat/completions")).ok()?;
            model.api_key = Some("fixture".into());
            return Some(model);
        }
        Some(model)
    }

    pub async fn complete(
        &self,
        client: &Client,
        prompt: &str,
        input: Value,
        limit: usize,
        timeout: Duration,
    ) -> Result<String, &'static str> {
        let mut body = json!({
            "model": self.model,
            "messages": [
                {"role":"system","content":prompt},
                {"role":"user","content":input.to_string()}
            ],
            "response_format":{"type":"json_object"}
        });
        if self.deepseek_format {
            body["temperature"] = json!(0.1);
            body["thinking"] = json!({"type":"disabled"});
            body["max_tokens"] = json!(limit);
        }
        let mut request = client
            .post(self.endpoint.clone())
            .timeout(timeout)
            .json(&body);
        if let Some(key) = &self.api_key {
            request = request.bearer_auth(key);
        }
        let mut response = request
            .send()
            .await
            .map_err(|_| "无法连接 AI 服务或请求超时")?;
        if !response.status().is_success() {
            tracing::warn!(status=%response.status(), "AI 服务请求失败");
            return Err("AI 服务请求失败，请检查密钥、模型和额度");
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| "无法读取 AI 响应")? {
            if bytes.len() + chunk.len() > 256 * 1024 {
                return Err("AI 响应过大");
            }
            bytes.extend_from_slice(&chunk);
        }
        let data: Value = serde_json::from_slice(&bytes).map_err(|_| "AI 响应格式无效")?;
        let choice = &data["choices"][0];
        if choice.get("finish_reason").is_some_and(|v| v != "stop") {
            return Err("AI 响应不完整");
        }
        choice["message"]["content"]
            .as_str()
            .map(str::to_owned)
            .ok_or("AI 未返回可用结果")
    }
}

fn setting(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}
