//! A separate, explicitly configured translator for public automatic jobs.
//! A lost response must not start a second potentially billable request.
use super::{Endpoint, Failure, Reply, Request, setting};
use reqwest::Client;
use serde::de::DeserializeOwned;
use std::{sync::Mutex, time::Instant};

pub(super) struct Standby {
    pub(super) endpoint: Box<Endpoint>,
    retry_primary: Mutex<Option<Instant>>,
}

impl Endpoint {
    pub(crate) fn with_standby(self, public_automation: bool) -> Self {
        if !public_automation {
            return self;
        }
        self.configure_standby(
            setting("MYMEDIA_TRANSLATION_FALLBACK_URL"),
            setting("MYMEDIA_TRANSLATION_FALLBACK_TOKEN"),
        )
    }

    pub(super) fn configure_standby(mut self, base: Option<String>, token: Option<String>) -> Self {
        if base.is_none() && token.is_none() {
            return self;
        }
        let backup = base
            .zip(token)
            .and_then(|(base, token)| Self::from_base(&base, token).ok())
            .filter(|other| other.url != self.url);
        if let Some(endpoint) = backup {
            self.standby = Some(Standby {
                endpoint: Box::new(endpoint),
                retry_primary: Mutex::new(None),
            });
        } else {
            tracing::warn!("备用翻译配置缺失、无效或地址重复，仅使用主服务");
        }
        self
    }

    pub(crate) async fn send<T: DeserializeOwned + From<String>>(
        &self,
        client: &Client,
        request: &Request,
    ) -> Result<Reply<T>, Failure> {
        self.send_checked(client, request, async || Ok(())).await
    }

    pub(crate) async fn send_checked<T: DeserializeOwned + From<String>>(
        &self,
        client: &Client,
        request: &Request,
        check: impl AsyncFnOnce() -> Result<(), &'static str>,
    ) -> Result<Reply<T>, Failure> {
        let Some(standby) = &self.standby else {
            return self.send_once(client, request).await;
        };
        let cooling = standby
            .retry_primary
            .lock()
            .ok()
            .is_some_and(|until| until.is_some_and(|at| Instant::now() < at));
        let backup = standby.endpoint.as_ref();
        let (first, second) = if cooling {
            (backup, self)
        } else {
            (self, backup)
        };
        match first.send_once(client, request).await {
            Err(error) if error.can_switch() => {
                // The lease or target language may have changed during the request.
                check()
                    .await
                    .map_err(|message| Failure::local("stale", message))?;
                let mut result = second.send_once(client, request).await;
                // Smaller requests would also be sent to the first endpoint.
                // A rate limit or outage there must veto that extra work.
                let combine =
                    |next| translation_core::combined_split(error.can_split_batch(), next);
                match &mut result {
                    Ok(reply) => reply.retryable = combine(reply.retryable),
                    Err(next) => {
                        next.split_batch = combine(Some(next.split_batch)).unwrap_or(false)
                    }
                }
                if result.is_ok() {
                    if let Ok(mut until) = standby.retry_primary.lock() {
                        *until =
                            (!cooling).then(|| Instant::now() + translation_core::PRIMARY_COOLDOWN);
                    }
                    tracing::info!(standby = !cooling, "翻译服务已切换");
                }
                result
            }
            result => result,
        }
    }
}
