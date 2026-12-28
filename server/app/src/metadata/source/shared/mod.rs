// Coalesce concurrent reads and reuse fresh episode metadata between scans.
use super::{Source, fail, fetch};
use crate::db::Result;
use crate::metadata::reuse;
use connectrpc::{ConnectError, ErrorCode};
use reqwest::RequestBuilder;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::OnceCell;

const MAX_AGE: Duration = Duration::from_secs(15 * 60);
const MAX_BYTES: usize = 48 * 1024 * 1024;
const MAX_ENTRIES: usize = 1024;

// Charge the cache for the parsed tree, including spare array capacity and
// an allowance for map nodes. Only the immutable tree is retained.
fn heap_size(value: &Value) -> usize {
    match value {
        Value::String(s) => s.capacity(),
        Value::Array(rows) => {
            rows.capacity() * size_of::<Value>() + rows.iter().map(heap_size).sum::<usize>()
        }
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| {
                size_of::<(String, Value)>() + 64 + key.capacity() + heap_size(value)
            })
            .sum(),
        _ => 0,
    }
}

const COOLDOWN: Duration = Duration::from_secs(60);
// The metadata queue allows retry delays as short as five seconds. An old
// outage must not consume those retries without making a new request.
const MIN_RETRY_DELAY: Duration = Duration::from_secs(5);
type Response = Arc<OnceCell<std::result::Result<(Arc<Value>, usize), (Instant, ConnectError)>>>;
struct Entry {
    started: Instant,
    response: Response,
}
type Cache = HashMap<blake3::Hash, Entry>;
static RESPONSES: LazyLock<Mutex<Cache>> = LazyLock::new(Mutex::default);

fn slot(cache: &mut Cache, key: blake3::Hash, since: Instant, due: Instant) -> Response {
    if let Some(entry) = cache.get(&key)
        && entry.started >= since
        && entry.started.elapsed() < MAX_AGE
        && !matches!(entry.response.get(), Some(Err((at, error))) if at.elapsed() >= COOLDOWN
            || *at < due && at.elapsed() >= MIN_RETRY_DELAY && Source::transient(error))
    {
        return entry.response.clone();
    }
    let response = Response::default();
    cache.insert(
        key,
        Entry {
            started: Instant::now(),
            response: response.clone(),
        },
    );
    if cache.len() > MAX_ENTRIES {
        trim(cache);
    }
    response
}

fn trim(cache: &mut Cache) {
    cache.retain(|_, entry| entry.started.elapsed() < MAX_AGE);
    let size = |entry: &Entry| {
        entry
            .response
            .get()
            .and_then(|v| v.as_ref().ok())
            .map_or(0, |(_, size)| *size)
    };
    let mut total: usize = cache.values().map(size).sum();
    while total > MAX_BYTES || cache.len() > MAX_ENTRIES {
        let Some((&key, entry)) = cache.iter().min_by_key(|(_, entry)| entry.started) else {
            break;
        };
        total -= size(entry);
        cache.remove(&key);
    }
}

impl Source {
    // MediaWiki can report an API failure inside a successful HTTP response.
    // Apply the same check to old database entries and newly fetched documents.
    fn wiki_error<'a>(&self, value: &'a Value) -> Option<&'a str> {
        if !matches!(self.name.as_str(), "wikidata" | "wikipedia") {
            return None;
        }
        let error = value
            .get("error")
            .filter(|v| !v.is_null())
            .or_else(|| value["errors"].as_array()?.first())?;
        Some(error["code"].as_str().unwrap_or("unknown"))
    }

    async fn checked_fetch(&self, request: RequestBuilder) -> Result<Value> {
        let retry = (self.name == "wikidata")
            .then(|| request.try_clone())
            .flatten();
        let mut data = fetch(request).await?;
        if self.wiki_error(&data) == Some("cirrussearch-too-busy-error")
            && let Some(request) = retry
        {
            // The network permit has already been released. Concurrent readers
            // share this one retry, then leave further backoff to the job queue.
            tokio::time::sleep(Duration::from_secs(2)).await;
            data = fetch(request).await?;
        }
        match self.wiki_error(&data) {
            None if !reuse::api_error(&data) => Ok(data),
            Some("missingtitle") => Err(ConnectError::not_found("来源页面不存在")),
            Some("cirrussearch-too-busy-error" | "maxlag" | "ratelimited") => {
                Err(ConnectError::resource_exhausted("元数据来源繁忙"))
            }
            _ => Err(ConnectError::failed_precondition("元数据来源未能完成请求")),
        }
    }

    // Include POST search filters and credential changes without retaining plaintext keys.
    fn request_key(&self, library: &str, request: &RequestBuilder) -> Option<blake3::Hash> {
        let req = request.try_clone()?.build().ok()?;
        let mut hash = blake3::Hasher::new();
        for part in [
            library,
            &self.name,
            &self.lang,
            &self.kind,
            &self.key,
            req.method().as_str(),
            req.url().as_str(),
        ] {
            hash.update(&(part.len() as u64).to_le_bytes());
            hash.update(part.as_bytes());
        }
        if let Some(auth) = req.headers().get(reqwest::header::AUTHORIZATION) {
            hash.update(&(auth.as_bytes().len() as u64).to_le_bytes());
            hash.update(auth.as_bytes());
        }
        if let Some(body) = req.body() {
            hash.update(body.as_bytes()?);
        }
        Some(hash.finalize())
    }

    pub(super) async fn shared(&self, request: RequestBuilder) -> Result<Arc<Value>> {
        self.shared_checked(request, &|_| true).await
    }

    pub(super) async fn shared_checked(
        &self,
        request: RequestBuilder,
        valid: &(dyn Fn(&Value) -> bool + Sync),
    ) -> Result<Arc<Value>> {
        let checked = |value: Arc<Value>| valid(&value).then_some(value).ok_or_else(fail);
        let Some((library, due)) = &self.batch else {
            return checked(Arc::new(self.checked_fetch(request).await?));
        };
        let Some(key) = self.request_key(library, &request) else {
            return checked(Arc::new(self.checked_fetch(request).await?));
        };
        let persistent = request
            .try_clone()
            .and_then(|r| r.build().ok())
            .is_some_and(|r| {
                (r.method() == reqwest::Method::GET && !r.url().path().contains("/search/"))
                    || r.url().path().ends_with("/v1/work/document")
            });
        let force = self.cache.as_ref().is_some_and(|(_, force)| *force);
        let since = if self.cache.is_some() && !force {
            Instant::now()
                .checked_sub(if persistent { MAX_AGE } else { COOLDOWN })
                .unwrap_or(*due)
        } else {
            *due
        };
        let response = slot(&mut RESPONSES.lock().unwrap(), key, since, *due);
        if let Some(Ok((value, _))) = response.get() {
            return checked(value.clone());
        }
        let result = response
            .get_or_init(|| async {
                let data = self
                    .load_response(key, request, persistent, valid)
                    .await
                    .map_err(|e| (Instant::now(), e))?;
                let size = heap_size(&data);
                Ok((Arc::new(data), size))
            })
            .await;
        if matches!(result, Err((_, e)) if !matches!(e.code, ErrorCode::DeadlineExceeded | ErrorCode::Unavailable | ErrorCode::NotFound))
        {
            let mut cache = RESPONSES.lock().unwrap();
            if cache
                .get(&key)
                .is_some_and(|e| Arc::ptr_eq(&response, &e.response))
            {
                cache.remove(&key);
            }
        }
        trim(&mut RESPONSES.lock().unwrap());
        let (value, _) = result.as_ref().map_err(|(_, e)| e.clone())?;
        checked(value.clone())
    }

    async fn load_response(
        &self,
        key: blake3::Hash,
        request: RequestBuilder,
        persistent: bool,
        valid: &(dyn Fn(&Value) -> bool + Sync),
    ) -> Result<Value> {
        let cache = self.cache.as_ref().filter(|_| persistent);
        if let Some((pool, false)) = cache
            && let Some(value) = reuse::read(pool, key).await
            && !reuse::api_error(&value)
            && valid(&value)
        {
            return Ok(value);
        }
        let value = self.checked_fetch(request).await?;
        if !valid(&value) {
            return Err(fail());
        }
        if let Some((pool, _)) = cache {
            reuse::write(pool, key, &value).await;
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests;
