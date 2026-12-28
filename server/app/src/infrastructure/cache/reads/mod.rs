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
    home_load: tokio::sync::Mutex<()>,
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

// A scheduled refresh can change the pending count without advancing the write
// revision. Use the same clock and predicate as the grouped catalogue query.
async fn grid_version(pool: &db::Db, library: &str) -> Result<String> {
    let row = sql_query(
        "SELECT coalesce((SELECT string_agg(revision::text, ',' ORDER BY writer)
         FROM mymedia.read_revision),'') || ':' || count(*)::text AS version
         FROM mymedia.catalog_card WHERE library_id=$1::uuid AND NOT active AND refresh_at<=now()",
    )
    .bind::<Text, _>(library)
    .get_result::<Stamp>(&mut *db::connection(pool).await?)
    .await
    .map_err(offline)?;
    Ok(row.version)
}

// A file may enter the refresh queue solely because time has passed.
// Mirror the listing's pending counter, not the grouped card count.
async fn files_version(pool: &db::Db, library: &str) -> Result<String> {
    let row = sql_query(
        "SELECT coalesce((SELECT string_agg(revision::text, ',' ORDER BY writer)
         FROM mymedia.read_revision),'') || ':' || count(*)::text AS version
         FROM mymedia.catalog_item WHERE library_id=$1::uuid AND NOT removed
         AND missing_since IS NULL AND refresh_at<=now()",
    )
    .bind::<Text, _>(library)
    .get_result::<Stamp>(&mut *db::connection(pool).await?)
    .await
    .map_err(offline)?;
    Ok(row.version)
}

fn first_grid(r: &CatalogRequest) -> bool {
    r.search_group == "series" && r.sort.is_empty() && first_page(r)
}

fn first_files(r: &CatalogRequest) -> bool {
    r.search_group.is_empty() && r.sort == "pinyin_asc" && first_page(r)
}

fn first_page(r: &CatalogRequest) -> bool {
    db::uuid(&r.library_id)
        && r.query.is_empty()
        && r.after.is_empty()
        && r.exact_series.is_empty()
        && r.contents_id.is_empty()
        && r.filter.is_empty()
        && r.criteria.is_empty()
        && r.item_ids.is_empty()
        && !r.all_libraries
        && !r.episode_index
        && !r.include_progress
}

const MAX_AGE: Duration = Duration::from_secs(20);
const REFRESH_AFTER: Duration = Duration::from_secs(14);

fn lookup<T: Clone>(
    entries: &Mutex<VecDeque<Entry<T>>>,
    key: &[u8],
    version: &str,
    age: Duration,
) -> Option<T> {
    let mut entries = entries.lock().ok()?;
    entries.retain(|entry| entry.created.elapsed() < MAX_AGE);
    entries
        .iter()
        .find(|e| e.key == key && e.version == version && e.created.elapsed() < age)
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
        if let Some(hit) = lookup(&self.home, &[], &version(pool).await?, MAX_AGE) {
            return Ok(hit);
        }
        self.load_home(pool, request, load, MAX_AGE).await
    }

    pub(crate) async fn warm_home(
        &self,
        pool: &db::Db,
        load: impl AsyncFnOnce(ShelfRequest) -> Result<ShelfResponse>,
    ) -> Result<()> {
        let request = ShelfRequest {
            action: "home".into(),
            ..Default::default()
        };
        self.load_home(pool, request, load, REFRESH_AFTER)
            .await
            .map(drop)
    }

    async fn load_home(
        &self,
        pool: &db::Db,
        request: ShelfRequest,
        load: impl AsyncFnOnce(ShelfRequest) -> Result<ShelfResponse>,
        age: Duration,
    ) -> Result<ShelfResponse> {
        // Recheck after waiting. A concurrent read or prefetch may have finished,
        // or a playback update may have committed in the meantime.
        let _guard = self.home_load.lock().await;
        let version = version(pool).await?;
        if let Some(hit) = lookup(&self.home, &[], &version, age) {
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
        let grid = first_grid(&request);
        let files = first_files(&request);
        let navigation = request.episode_index
            && request.display_only
            && !request.exact_series.is_empty()
            && request.sort == "last_watch_desc";
        if !grid
            && !files
            && (!request.skip_stats
                || !request.after.is_empty()
                || !request.contents_id.is_empty()
                || !request.filter.is_empty()
                || !request.criteria.is_empty()
                || (!navigation && !matches!(request.sort.as_str(), "" | "added_desc"))
                || request.search_group == "series")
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
        let mut version = if grid {
            grid_version(pool, &request.library_id).await?
        } else if files {
            files_version(pool, &request.library_id).await?
        } else {
            version(pool).await?
        };
        if !request.query.is_empty() && request.exact_series.is_empty() {
            version.push_str(&format!(":{}", position.load(Ordering::Relaxed)));
        }
        if let Some(hit) = lookup(entries, &key, &version, MAX_AGE) {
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
