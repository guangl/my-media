use super::{BAD, public};
use crate::subscriptions::prepare::cache;
use crate::subtitles::{
    Task,
    providers::{self, UNAVAILABLE},
    rate::Limit,
};
use regex::Regex;
use reqwest::{Client, Url, header};
use serde_json::Value;
use std::{
    sync::LazyLock,
    time::{Duration, Instant},
};
use subtitle_core::Work;
use tokio::time::timeout;

const REQUEST: Duration = Duration::from_secs(9);
static LIMIT: Limit = Limit::new(Duration::from_secs(1));

pub(super) struct Access {
    client: Client,
    remaining: Duration,
}

pub(super) fn url(path: &str) -> Url {
    let mut endpoint = Url::parse("https://archive.org/").unwrap();
    endpoint.set_path(path);
    endpoint
}

// Only IA's HTTPS storage mirrors may serve the exact same indexed SRT.
// Search/metadata redirects, signed URLs and unrelated paths are not followed.
pub(super) fn mirror(original: &Url, location: &str) -> Option<Url> {
    static HOST: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:ia|dn)[0-9]{3,12}(?:\.[a-z]{2})?\.archive\.org$").unwrap()
    });
    let tail = original.path().strip_prefix("/download/")?;
    let next = Url::parse(location).ok()?;
    let (disk, path) = next.path().strip_prefix('/')?.split_once("/items/")?;
    (next.scheme() == "https"
        && HOST.is_match(next.host_str()?)
        && next.port().is_none()
        && next.username().is_empty()
        && next.password().is_none()
        && next.fragment().is_none()
        && next.query().is_none()
        && !disk.is_empty()
        && disk.bytes().all(|c| c.is_ascii_digit())
        && path == tail
        && path.ends_with(".srt"))
    .then_some(next)
}

impl Access {
    pub(super) fn new() -> Work<Self> {
        Ok(Self {
            client: providers::client()?,
            remaining: Duration::from_secs(24),
        })
    }

    pub(super) async fn json(&mut self, task: &Task, url: Url, limit: usize) -> Work<Value> {
        serde_json::from_slice(&self.get(task, url, limit).await?).map_err(|_| BAD)
    }

    pub(super) async fn get(&mut self, task: &Task, url: Url, limit: usize) -> Work<Vec<u8>> {
        if !public(task) || !task.valid() || (task.auto_fill && !task.auto_enabled()) {
            return Err(UNAVAILABLE);
        }
        if let Some(bytes) = cache::read(url.as_str(), limit).await {
            return Ok(bytes);
        }
        let start = Instant::now();
        let result = timeout(self.remaining, self.read(Some(task), url, limit)).await;
        self.remaining = self.remaining.saturating_sub(start.elapsed());
        result.unwrap_or(Err(UNAVAILABLE))
    }

    pub(super) async fn early(&self, url: Url, limit: usize) -> Work<Vec<u8>> {
        self.read(None, url, limit).await
    }

    async fn read(&self, task: Option<&Task>, mut url: Url, limit: usize) -> Work<Vec<u8>> {
        for step in 0..=1 {
            LIMIT.permit().await?;
            if task.is_some_and(|task| {
                !public(task) || !task.valid() || (task.auto_fill && !task.auto_enabled())
            }) {
                return Err(UNAVAILABLE);
            }
            let mut response = self
                .client
                .get(url.clone())
                .header(
                    header::USER_AGENT,
                    concat!("MyMedia v", env!("CARGO_PKG_VERSION")),
                )
                .timeout(REQUEST)
                .send()
                .await
                .map_err(|_| UNAVAILABLE)?;
            LIMIT.check(&response)?;
            match response.status().as_u16() {
                200 => {}
                301 | 302 | 303 | 307 | 308 if step == 0 => {
                    let location = response
                        .headers()
                        .get(header::LOCATION)
                        .and_then(|v| v.to_str().ok());
                    url = location.and_then(|s| mirror(&url, s)).ok_or(BAD)?;
                    continue;
                }
                404 | 410 => return Err(BAD),
                _ => return Err(UNAVAILABLE),
            }
            if response.content_length().is_some_and(|n| n > limit as u64) {
                return Err(BAD);
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|_| UNAVAILABLE)? {
                if bytes.len() + chunk.len() > limit {
                    return Err(BAD);
                }
                bytes.extend_from_slice(&chunk);
            }
            return Ok(bytes);
        }
        Err(UNAVAILABLE)
    }
}
