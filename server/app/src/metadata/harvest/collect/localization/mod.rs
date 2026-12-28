// Adapted for MyMedia from guangl/collect-metadata 4552833 (Apache-2.0).
use translation_core as policy;

use futures_util::{StreamExt, stream};
use reqwest::Client;
use serde_json::json;

use crate::infrastructure::translation_client::{
    Endpoint, Failure, Reply, Request, translation_retries,
};
use crate::metadata::reuse;
use metadata_providers::diagnostics;

use metadata_providers::{
    collect::LookupResponse,
    localization::{Localization, Texts, Translations, is_episode_field, prepare_fields},
};
pub(in crate::metadata::harvest) struct LanguageSettings {
    translator: Option<Translator>,
}
impl LanguageSettings {
    pub(super) async fn localize_lookup(
        &self,
        client: &Client,
        mut response: LookupResponse,
        targets: Vec<String>,
    ) -> LookupResponse {
        if let Some(job) = Localization::prepare(&mut response, &targets) {
            let variants = self
                .localize(
                    client,
                    "manual",
                    &targets,
                    &job.texts,
                    &job.official,
                    &Translations::new(),
                )
                .await;
            job.apply(&mut response, &targets, variants);
        }
        response
    }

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
        let deadline = tokio::time::Instant::now() + policy::METADATA_DEADLINE;
        let targets = targets.to_vec();
        stream::iter(targets)
            .map(|target| async move {
                let (mut localized, missing) = prepare_fields(&target, texts, official, cached);
                if let Some(translator) = &self.translator {
                    // Bound time and provider load for large series. Keep original text for
                    // any fields not returned successfully within this request's budget.
                    for batch in translation_core::metadata_batches(&missing) {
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
        let first = self
            .request(client, target, batch)
            .await
            .map_err(|e| (e.status, e.can_repeat()));
        let result = policy::retry_gateway(first, async || {
            let (episode, work): (Vec<_>, Vec<_>) = batch
                .iter()
                .copied()
                .partition(|(key, _)| is_episode_field(key));
            if episode.is_empty() || work.is_empty() {
                return self.request(client, target, batch).await.ok();
            }
            let mut fields = self.request(client, target, &episode).await.ok()?;
            if let Ok(Ok(more)) = tokio::time::timeout_at(
                deadline - policy::METADATA_RESERVE,
                self.request(client, target, &work),
            )
            .await
            .inspect_err(|_| translation_deadline())
            {
                fields.extend(more);
            }
            Some(fields)
        })
        .await;
        if result.is_none() {
            *self.retry_after.lock().ok()? =
                Some(tokio::time::Instant::now() + policy::METADATA_COOLDOWN);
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
            retries: translation_retries(),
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
                if !policy::valid_metadata_text(value) {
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

pub(in crate::metadata::harvest) fn configured() -> bool {
    Endpoint::metadata().is_some()
}
