// Only share work-level responses between episodes already due when a request starts.
use super::{Source, fetch};
use crate::db::Result;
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

type Response = Arc<OnceCell<(Arc<Value>, usize)>>;
struct Entry {
    started: Instant,
    response: Response,
}
type Cache = HashMap<blake3::Hash, Entry>;
static RESPONSES: LazyLock<Mutex<Cache>> = LazyLock::new(Mutex::default);

fn slot(cache: &mut Cache, key: blake3::Hash, due: Instant) -> Response {
    if let Some(entry) = cache.get(&key)
        && entry.started >= due
        && entry.started.elapsed() < MAX_AGE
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
    let size = |entry: &Entry| entry.response.get().map_or(0, |(_, size)| *size);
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
        if let Some(body) = req.body() {
            hash.update(body.as_bytes()?);
        }
        Some(hash.finalize())
    }

    pub(super) async fn shared(&self, request: RequestBuilder) -> Result<Arc<Value>> {
        let Some((library, due)) = &self.batch else {
            return fetch(request).await.map(Arc::new);
        };
        let Some(key) = self.request_key(library, &request) else {
            return fetch(request).await.map(Arc::new);
        };
        let response = slot(&mut RESPONSES.lock().unwrap(), key, *due);
        // No map lock or network permit is held by waiters. Failure or cancellation
        // leaves the cell empty so the next episode can retry.
        if let Some((value, _)) = response.get() {
            return Ok(value.clone());
        }
        let (value, _) = response
            .get_or_try_init(|| async {
                let data = fetch(request).await?;
                let size = heap_size(&data);
                Ok::<_, connectrpc::ConnectError>((Arc::new(data), size))
            })
            .await?;
        trim(&mut RESPONSES.lock().unwrap());
        Ok(value.clone())
    }
}

#[cfg(test)]
mod tests;
