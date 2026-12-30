//! Persistent library artwork. Keep the provider URL in catalog records for refreshes.
use super::endpoint;
use crate::infrastructure::db::TextRow;
use crate::{infrastructure::db, infrastructure::db::Database};
use axum::{
    extract::Path,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use futures_util::{StreamExt, stream};
use metadata_providers::artwork::{self as images, BACKDROP_SIZES, TMDB_BASE};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};
use tokio::{fs, sync::Mutex, time::sleep};

type Failures = Mutex<HashMap<String, Instant>>;
static LOCKS: LazyLock<[Failures; 64]> =
    LazyLock::new(|| std::array::from_fn(|_| Mutex::new(HashMap::new())));

pub(super) async fn cached(size: &str, name: &str, background: bool) -> Option<Vec<u8>> {
    let url = images::tmdb_url(size, name)?;
    let dir = db::data().join("shared/metadata/tmdb").join(size);
    let path = dir.join(name);
    if background && fs::try_exists(&path).await.ok()? {
        return Some(Vec::new());
    }
    if let Ok(bytes) = fs::read(&path).await {
        return Some(bytes);
    }
    let slot = blake3::hash(name.as_bytes()).as_bytes()[0] as usize % LOCKS.len();
    let mut failures = LOCKS[slot].lock().await;
    if let Ok(bytes) = fs::read(&path).await {
        return Some(bytes);
    }
    failures.retain(|_, at| at.elapsed() < Duration::from_secs(60));
    if failures.contains_key(&url) {
        return None;
    }
    let result = images::cover(Some(&endpoint().ok()?), &url).await;
    if result.is_none() && failures.len() < 64 {
        failures.insert(url, Instant::now());
    }
    let bytes = result?;
    fs::create_dir_all(&dir).await.ok()?;
    let temp = dir.join(format!(".{name}.tmp"));
    fs::write(&temp, &bytes).await.ok()?;
    fs::rename(temp, path).await.ok()?;
    Some(bytes)
}

pub(crate) async fn serve(Path((size, name)): Path<(String, String)>) -> Response {
    let Some(bytes) = cached(&size, &name, false).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mime = match images::extension(&bytes) {
        Some("jpg") => "image/jpeg",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    (
        [
            (header::CONTENT_TYPE, mime),
            (
                header::CACHE_CONTROL,
                "private, max-age=31536000, immutable",
            ),
        ],
        bytes,
    )
        .into_response()
}

// Cache provider data only. Ownership, progress and favorites are joined on each read.
pub(super) async fn document(
    kind: &str,
    key: &str,
    fetch: impl Future<Output = db::Result<Value>>,
) -> db::Result<Value> {
    static DOCUMENTS: [Mutex<()>; 64] = [const { Mutex::const_new(()) }; 64];
    let digest = blake3::hash(key.as_bytes());
    let dir = db::data().join("shared/metadata").join(kind);
    let dest = dir.join(digest.to_hex().as_str());
    let _guard = DOCUMENTS[digest.as_bytes()[0] as usize % DOCUMENTS.len()]
        .lock()
        .await;
    if let Ok(bytes) = fs::read(&dest).await
        && let Ok(data) = serde_json::from_slice(&bytes)
    {
        return Ok(data);
    }
    let data = fetch.await?;
    if !data.is_null()
        && data.as_array().is_none_or(|a| !a.is_empty())
        && fs::create_dir_all(&dir).await.is_ok()
        && let Ok(bytes) = serde_json::to_vec(&data)
    {
        let temp = dest.with_extension("tmp");
        if fs::write(&temp, bytes).await.is_ok() {
            let _ = fs::rename(temp, dest).await;
        }
    }
    Ok(data)
}

pub(crate) async fn portraits(database: Arc<Database>) {
    loop {
        sleep(Duration::from_secs(45)).await;
        let Ok(pool) = database.ready().await else {
            continue;
        };
        let Ok(mut conn) = db::connection(pool).await else {
            continue;
        };
        let rows = sql_query(crate::infrastructure::db::projection::render(
            "SELECT p.person_id AS data FROM mymedia.catalog_credit p
             JOIN mymedia.catalog_item c ON c.id=p.item_id
             WHERE NOT c.removed AND c.provider=@{guide} AND p.person_id ~ @{person_id}
             GROUP BY 1 ORDER BY max(c.changed_at) DESC",
        ))
        .load::<TextRow>(&mut *conn)
        .await;
        drop(conn);
        let mut failures = 0;
        for row in rows.unwrap_or_default() {
            let digest = blake3::hash(row.data.as_bytes());
            if fs::try_exists(
                db::data()
                    .join("shared/metadata/people")
                    .join(digest.to_hex().as_str()),
            )
            .await
            .unwrap_or(false)
            {
                continue;
            }
            crate::infrastructure::resources::yield_to_playback().await;
            if super::people::record(pool, &row.data).await.is_err() {
                failures += 1;
                if failures >= 5 {
                    break;
                }
            } else {
                failures = 0;
            }
            sleep(Duration::from_millis(300)).await;
        }
        sleep(Duration::from_secs(900)).await;
    }
}

async fn references(pool: &db::Db) -> db::Result<Vec<TextRow>> {
    sql_query("SELECT data FROM (WITH media AS MATERIALIZED (SELECT DISTINCT meta_season_poster season_poster,meta_landscape landscape,meta_backdrop backdrop,meta_logo logo,meta_gallery gallery,meta_poster poster FROM mymedia.catalog_item WHERE NOT removed)
 SELECT replace(backdrop,$2,$3) data FROM media UNION SELECT backdrop FROM media UNION SELECT season_poster FROM media UNION SELECT landscape FROM media UNION SELECT logo FROM media UNION SELECT poster FROM media UNION SELECT regexp_split_to_table(gallery,chr(10)) FROM media UNION SELECT meta_still FROM mymedia.catalog_item WHERE NOT removed UNION SELECT poster FROM mymedia.collection_source UNION SELECT backdrop FROM mymedia.collection_source UNION SELECT poster FROM mymedia.collection_part ) refs WHERE data LIKE $1 ORDER BY data")
        .bind::<Text,_>(format!("{TMDB_BASE}%"))
        .bind::<Text,_>(BACKDROP_SIZES.0)
        .bind::<Text,_>(BACKDROP_SIZES.1)
        .load(&mut *db::connection(pool).await?).await.map_err(db::offline)
}

// Warm the exact assets used by the portable work snapshot. The background
// monitor still retries unavailable images without holding a metadata lease.
pub(super) async fn persist(fields: &Value) {
    let urls = [
        "poster",
        "seasonPoster",
        "still",
        "backdrop",
        "landscape",
        "logo",
        "gallery",
    ]
    .into_iter()
    .flat_map(|key| fields[key].as_str().unwrap_or_default().lines())
    .filter_map(images::tmdb_parts)
    .take(18)
    .map(|(size, name)| (size.to_owned(), name.to_owned()))
    .collect::<Vec<_>>();
    if urls.is_empty() {
        return;
    }
    let work = stream::iter(urls).for_each_concurrent(3, |(size, name)| async move {
        let _ = cached(&size, &name, true).await;
    });
    let _ = tokio::time::timeout(Duration::from_secs(8), work).await;
}

pub(crate) async fn monitor(database: Arc<Database>) {
    loop {
        sleep(Duration::from_secs(60)).await;
        let Ok(pool) = database.ready().await else {
            continue;
        };
        let Ok(rows) = references(pool).await else {
            continue;
        };
        let mut failed = 0;
        for row in rows {
            if let Some((size, name)) = images::tmdb_parts(&row.data)
                && cached(size, name, true).await.is_none()
            {
                failed += 1;
            }
        }
        if failed > 0 {
            tracing::warn!(failed, "artwork downloads pending retry");
            sleep(Duration::from_secs(600)).await;
        }
    }
}
