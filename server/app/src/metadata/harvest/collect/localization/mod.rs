// Adapted for MyMedia from guangl/collect-metadata 4552833 (Apache-2.0).
use std::{collections::BTreeMap, time::Duration};

use futures_util::{StreamExt, stream};
use reqwest::Client;
use serde_json::{Value, json};

use crate::metadata::harvest::diagnostics;
use crate::metadata::reuse;
use crate::translation_client::{Endpoint, Failure, Reply, Request};

pub(super) mod records;

pub(crate) const DEFAULT: &str = "zh-CN";
const MAX_LANGUAGES: usize = 8;

pub(in crate::metadata::harvest) struct LanguageSettings {
    translator: Option<Translator>,
}
impl LanguageSettings {
    pub(in crate::metadata::harvest) fn new() -> Self {
        Self::with_automatic_fallback(false)
    }
    pub(in crate::metadata::harvest) fn with_automatic_fallback(enabled: bool) -> Self {
        Self {
            translator: Translator::from_environment(enabled),
        }
    }
    pub(in crate::metadata::harvest) fn can_translate(&self) -> bool {
        self.translator.is_some()
    }
    pub(crate) async fn localize(
        &self,
        client: &Client,
        scope: &str,
        targets: &[String],
        texts: &Texts,
        official: &Translations,
        cached: &Translations,
    ) -> Translations {
        // The translation service drafts and reviews each batch before replying.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(40);
        let targets = targets.to_vec();
        stream::iter(targets)
            .map(|target| async move {
                let native = official.get(&target);
                let previous = cached.get(&target);
                let mut localized = native.cloned().unwrap_or_default();
                let mut missing = Vec::new();
                for (key, text) in texts {
                    if localized.contains_key(key) {
                        continue;
                    }
                    if let Some(existing) = previous.and_then(|fields| fields.get(key)) {
                        localized.insert(key.clone(), existing.clone());
                    } else if already_localized(text, &target) {
                        localized.insert(key.clone(), text.clone());
                    } else if text.chars().count() <= 4000 {
                        missing.push((key, text));
                    }
                }
                if let Some(translator) = &self.translator {
                    // Bound time and provider load for large series. Keep original text for
                    // any fields not returned successfully within this request's budget.
                    let mut offset = 0;
                    let mut size = 0;
                    for end in 0..=missing.len() {
                        let next = missing.get(end).map_or(0, |(_, text)| text.len());
                        if end == missing.len() || end - offset == 24 || size + next > 16_000 {
                            if end > offset {
                                let batch = &missing[offset..end];
                                let Ok(Some(translated)) = tokio::time::timeout_at(
                                    deadline,
                                    translator.translate(client, scope, &target, batch, deadline),
                                )
                                .await
                                .inspect_err(|_| translation_deadline()) else {
                                    break;
                                };
                                localized.extend(translated);
                            }
                            offset = end;
                            size = 0;
                        }
                        size += next;
                    }
                }
                (target, localized)
            })
            .buffer_unordered(4)
            .filter(|(_, fields)| std::future::ready(!fields.is_empty()))
            .collect()
            .await
    }
}

fn translation_deadline() {
    diagnostics::warn(
        "translation_deadline",
        json!({"message": "元数据翻译超过总时限。未返回的字段保留原文，请检查翻译服务的负载和请求记录后再刷新"}),
    );
}

pub(crate) type Texts = BTreeMap<String, String>;
pub(crate) type Translations = BTreeMap<String, Texts>;

pub(in crate::metadata::harvest) fn normalize_languages(
    input: Vec<String>,
) -> Result<Vec<String>, String> {
    if input.len() > MAX_LANGUAGES {
        return Err(format!("最多选择 {MAX_LANGUAGES} 种元数据语言。"));
    }
    let mut languages = Vec::new();
    for tag in input {
        let tag = normalize_locale(&tag).ok_or("无效的语言代码，例如 zh-CN、ja 或 en-US。")?;
        if !languages.contains(&tag) {
            languages.push(tag);
        }
    }
    if languages.is_empty() {
        languages.push(DEFAULT.into());
    }
    Ok(languages)
}

pub(crate) fn normalize_locale(value: &str) -> Option<String> {
    let value = value.trim().to_ascii_lowercase().replace('_', "-");
    let mut parts = value.split('-');
    let base = parts.next()?;
    if matches!(base, "und" | "zxx" | "mul") {
        return None;
    }
    let base = if base == "chi" { "zh" } else { base };
    let language = match base.len() {
        2 => isolang::Language::from_639_1(base)?,
        3 => isolang::Language::from_639_3(base)?,
        _ => return None,
    };
    let base = language.to_639_1().unwrap_or_else(|| language.to_639_3());
    let mut script = None;
    let mut region = None;
    for part in parts {
        if part.len() == 4
            && script.is_none()
            && region.is_none()
            && part.bytes().all(|c| c.is_ascii_lowercase())
        {
            script = Some(part);
        } else if region.is_none()
            && ((part.len() == 2 && part.bytes().all(|c| c.is_ascii_lowercase()))
                || (part.len() == 3 && part.bytes().all(|c| c.is_ascii_digit())))
        {
            region = Some(part);
        } else {
            return None;
        }
    }
    if base == "zh" {
        return Some(
            match (script, region) {
                (Some("hant"), Some("hk")) | (None, Some("hk")) => "zh-HK",
                (Some("hant"), _) | (None, Some("tw" | "mo")) => "zh-TW",
                _ => "zh-CN",
            }
            .into(),
        );
    }
    let mut tag = base.to_owned();
    if let Some(script) = script {
        tag.push('-');
        tag.push_str(&script[..1].to_ascii_uppercase());
        tag.push_str(&script[1..]);
    }
    if let Some(region) = region {
        tag.push('-');
        tag.push_str(&region.to_ascii_uppercase());
    }
    Some(tag)
}

pub(crate) fn language_base(locale: &str) -> &str {
    locale.split('-').next().unwrap_or(locale)
}

fn already_localized(text: &str, target: &str) -> bool {
    let base = language_base(target);
    // A language detector cannot infer regional spelling or distinguish Chinese scripts.
    // For Chinese, trust explicit provider translations or let the backend normalize it.
    if base == "zh" {
        return false;
    }
    whatlang::detect(text).is_some_and(|info| {
        info.is_reliable()
            && isolang::Language::from_639_3(info.lang().code()).is_some_and(|language| {
                base == language.to_639_1().unwrap_or_else(|| language.to_639_3())
            })
    })
}

struct Translator {
    endpoint: Endpoint,
    permits: tokio::sync::Semaphore,
    retry_after: std::sync::Mutex<Option<tokio::time::Instant>>,
}

impl Translator {
    fn from_environment(public_automation: bool) -> Option<Self> {
        Some(Self {
            endpoint: Endpoint::metadata_for(public_automation)?,
            permits: tokio::sync::Semaphore::new(1),
            retry_after: std::sync::Mutex::new(None),
        })
    }

    async fn translate(
        &self,
        client: &Client,
        scope: &str,
        target: &str,
        batch: &[(&String, &String)],
        deadline: tokio::time::Instant,
    ) -> Option<Texts> {
        let body = serde_json::to_vec(batch).ok()?;
        let [url, token, backup, backup_token] = self.endpoint.cache_identity();
        let key = reuse::digest(&[
            b"translation",
            scope.as_bytes(),
            url,
            token,
            backup,
            backup_token,
            target.as_bytes(),
            &body,
        ]);
        let result = reuse::recent(key, async {
            let fields = self
                .uncached(client, target, batch, deadline)
                .await
                .ok_or(())?;
            serde_json::to_string(&fields).map(Some).map_err(|_| ())
        })
        .await
        .ok()??;
        serde_json::from_str(&result).ok()
    }

    async fn uncached(
        &self,
        client: &Client,
        target: &str,
        batch: &[(&String, &String)],
        deadline: tokio::time::Instant,
    ) -> Option<Texts> {
        let _permit = self.permits.acquire().await.ok()?;
        if self
            .retry_after
            .lock()
            .ok()?
            .is_some_and(|retry| tokio::time::Instant::now() < retry)
        {
            return None;
        }
        // One malformed model reply must not suppress all sibling episodes.
        // Retry only a gateway failure, within localize's original deadline.
        let result = match self.request(client, target, batch).await {
            Ok(fields) => Some(fields),
            Err(details) if details.status == Some(502) && details.retryable => {
                let (episode, work): (Vec<_>, Vec<_>) =
                    batch.iter().copied().partition(|(key, _)| {
                        matches!(key.as_str(), "episodeTitle" | "episodeSummary")
                    });
                if episode.is_empty() || work.is_empty() {
                    self.request(client, target, batch).await.ok()
                } else if let Ok(mut fields) = self.request(client, target, &episode).await {
                    // Keep a completed episode even if the work retry runs out of time.
                    if let Ok(Ok(other)) = tokio::time::timeout_at(
                        deadline - Duration::from_millis(100),
                        self.request(client, target, &work),
                    )
                    .await
                    .inspect_err(|_| translation_deadline())
                    {
                        fields.extend(other);
                    }
                    Some(fields)
                } else {
                    None
                }
            }
            Err(_) => None,
        };
        if result.is_none() {
            *self.retry_after.lock().ok()? =
                Some(tokio::time::Instant::now() + Duration::from_secs(30));
        }
        result
    }

    async fn request(
        &self,
        client: &Client,
        target: &str,
        batch: &[(&String, &String)],
    ) -> Result<Texts, Failure> {
        let request = Request {
            target_language: target.to_owned(),
            fields: batch.iter().map(|(key, _)| (*key).clone()).collect(),
            texts: batch.iter().map(|(_, text)| (*text).clone()).collect(),
            ..Request::default()
        };
        let result: Reply<Option<String>> = self
            .endpoint
            .send(client, &request)
            .await
            .inspect_err(|details| {
                diagnostics::warn("translation_request_failed", json!(details));
            })?;
        Ok(batch
            .iter()
            .zip(result.translations)
            .filter_map(|((key, _), value)| {
                let value = value?;
                let value = value.trim();
                if value.is_empty() || value.contains('\0') || value.chars().count() > 8000 {
                    diagnostics::warn(
                        "translation_invalid_text",
                        json!({"message": "元数据译文为空、含 NUL 或超过 8000 字，已保留原文。请核对翻译服务的返回格式"}),
                    );
                    return None;
                }
                Some(((*key).clone(), value.to_owned()))
            })
            .collect())
    }
}

pub(crate) fn text(value: &Value) -> Option<&str> {
    value
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

pub(in crate::metadata::harvest) fn configured() -> bool {
    Endpoint::metadata().is_some()
}
