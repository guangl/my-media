use crate::infrastructure::db::{self, Result, offline};
use crate::mymedia::v1::{CatalogRequest, CatalogResponse, ShelfRequest, ShelfResponse};
use buffa::Message;
use diesel::{QueryableByName, sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use std::collections::VecDeque;
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct Reads {
    pages: Mutex<VecDeque<Entry<CatalogResponse>>>,
    episodes: Mutex<VecDeque<Entry<CatalogResponse>>>,
    episode_loads: [tokio::sync::Mutex<()>; 16],
    home: Mutex<VecDeque<Entry<ShelfResponse>>>,
}

struct Entry<T> {
    key: Vec<u8>,
    version: String,
    created: Instant,
    value: T,
}

#[derive(QueryableByName)]
struct Stamp {
    #[diesel(sql_type = Text)]
    version: String,
}

async fn version(pool: &db::Db) -> Result<String> {
    let row = sql_query(
        "SELECT (now() AT TIME ZONE 'Asia/Shanghai')::date::text || ':' ||
        coalesce(string_agg(revision::text, ',' ORDER BY writer),'') AS version
        FROM mymedia.read_revision",
    )
    .get_result::<Stamp>(&mut *db::connection(pool).await?)
    .await
    .map_err(offline)?;
    Ok(row.version)
}

fn lookup<T: Clone>(entries: &Mutex<VecDeque<Entry<T>>>, key: &[u8], version: &str) -> Option<T> {
    let mut entries = entries.lock().ok()?;
    entries.retain(|entry| entry.created.elapsed() < Duration::from_secs(20));
    entries
        .iter()
        .find(|e| e.key == key && e.version == version)
        .map(|e| e.value.clone())
}

fn save<T: Message>(entries: &Mutex<VecDeque<Entry<T>>>, entry: Entry<T>, limit: usize) {
    if entry.value.encoded_len() > 768 * 1024 || entry.key.len() > 4096 {
        return;
    }
    if let Ok(mut entries) = entries.lock() {
        entries.retain(|e| e.key != entry.key);
        entries.push_front(entry);
        entries.truncate(limit);
    }
}

impl Reads {
    pub(crate) async fn shelf(
        &self,
        pool: &db::Db,
        request: ShelfRequest,
        load: impl AsyncFnOnce(ShelfRequest) -> Result<ShelfResponse>,
    ) -> Result<ShelfResponse> {
        if request.action != "home" {
            return load(request).await;
        }
        let version = version(pool).await?;
        if let Some(hit) = lookup(&self.home, &[], &version) {
            return Ok(hit);
        }
        let value = load(request).await?;
        save(
            &self.home,
            Entry {
                key: Vec::new(),
                version,
                created: Instant::now(),
                value: value.clone(),
            },
            1,
        );
        Ok(value)
    }

    pub(crate) async fn catalog(
        &self,
        pool: &db::Db,
        position: &AtomicU64,
        request: CatalogRequest,
        load: impl AsyncFnOnce(CatalogRequest) -> Result<CatalogResponse>,
    ) -> Result<CatalogResponse> {
        // Only cache browsing responses. Administrative counts, random orders,
        // pagination and state filters must always be computed from live data.
        let navigation = request.episode_index
            && request.display_only
            && !request.exact_series.is_empty()
            && request.sort == "last_watch_desc";
        if !request.skip_stats
            || !request.after.is_empty()
            || !request.contents_id.is_empty()
            || !request.filter.is_empty()
            || !request.criteria.is_empty()
            || (!navigation && !matches!(request.sort.as_str(), "" | "added_desc"))
            || request.search_group == "series"
        {
            return load(request).await;
        }
        let key = request.encode_to_vec();
        // Banner prefetch and detail navigation often overlap. Wait before reading
        // the revision so progress committed during a load is visible to waiters.
        let (entries, limit, _guard) = if navigation {
            let slot = usize::from(blake3::hash(&key).as_bytes()[0]) % self.episode_loads.len();
            (
                &self.episodes,
                8,
                Some(self.episode_loads[slot].lock().await),
            )
        } else {
            (&self.pages, 32, None)
        };
        let mut version = version(pool).await?;
        if !request.query.is_empty() && request.exact_series.is_empty() {
            version.push_str(&format!(":{}", position.load(Ordering::Relaxed)));
        }
        if let Some(hit) = lookup(entries, &key, &version) {
            return Ok(hit);
        }
        let value = load(request).await?;
        if !value.literal_search {
            save(
                entries,
                Entry {
                    key,
                    version,
                    created: Instant::now(),
                    value: value.clone(),
                },
                limit,
            );
        }
        Ok(value)
    }
}

#[cfg(test)]
#[path = "../../../../../tests/app/infrastructure/cache/reads/tests.rs"]
mod tests;
