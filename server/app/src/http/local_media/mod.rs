//! Read only the file and content units selected by the scanner for this revision.
use crate::{infrastructure::db::Database, library, media};
use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use diesel::{
    OptionalExtension, QueryableByName, sql_query,
    sql_types::{BigInt, Integer, Nullable, Text},
};
use diesel_async::RunQueryDsl;
use media_format_core::audio::music_mime;
use serde_json::json;
use std::{fs::File, os::unix::fs::OpenOptionsExt, path::Path as FilePath, sync::Arc};
use tokio::{sync::Semaphore, task::spawn_blocking};
use uuid::Uuid;

mod books;
#[cfg(test)]
#[path = "../../../../tests/app/http/local_media/tests.rs"]
mod tests;

pub(super) fn routes(database: Arc<Database>) -> Router {
    Router::new()
        .route("/api/local-media/{id}/{revision}/audio", get(audio))
        .route(
            "/api/local-media/{id}/{revision}/{section}/{index}",
            get(book),
        )
        .route_layer(middleware::from_fn(protect))
        .route("/api/local-media/capabilities", get(capabilities))
        .with_state(database)
}

async fn capabilities() -> impl IntoResponse {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "enabled": library::non_video_enabled() })),
    )
}

async fn protect(request: Request, next: Next) -> Response {
    if !library::non_video_enabled() {
        return StatusCode::NOT_FOUND.into_response();
    }
    // The outer middleware checks Origin. Also reject embedded media requests
    // from sibling origins, which may omit Origin entirely.
    if request
        .headers()
        .get("sec-fetch-site")
        .is_some_and(|site| site != "same-origin")
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("same-origin"),
    );
    response
}

#[derive(QueryableByName)]
struct Indexed {
    #[diesel(sql_type = Text)]
    root: String,
    #[diesel(sql_type = Text)]
    path: String,
    #[diesel(sql_type = Text)]
    fingerprint: String,
    #[diesel(sql_type = Text)]
    title: String,
    #[diesel(sql_type = Nullable<BigInt>)]
    line: Option<i64>,
    #[diesel(sql_type = Nullable<BigInt>)]
    next_line: Option<i64>,
}

impl Indexed {
    async fn load(
        db: &Database,
        id: &str,
        revision: i64,
        kind: &str,
        index: u16,
    ) -> Result<Self, StatusCode> {
        let id = Uuid::parse_str(id).map_err(|_| StatusCode::BAD_REQUEST)?;
        let mut conn = db
            .conn()
            .await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        // The public index is zero-based. The catalog and TXT lines start at 1.
        sql_query(
            "SELECT c.root,c.path,c.fingerprint,coalesce(t.title,'') AS title,
                    t.line,n.line AS next_line
             FROM mymedia.catalog_item c
             JOIN mymedia.library l ON l.id=c.library_id
             JOIN mymedia.catalog_content t ON t.item_id=c.id AND t.position=$4
             LEFT JOIN mymedia.catalog_content n ON n.item_id=c.id AND n.position=t.position+1
             WHERE c.id=$1::uuid AND c.revision=$2 AND l.kind=$3
               AND NOT l.retired AND c.root=ANY(l.roots) AND NOT c.root=ANY(l.unavailable)
               AND NOT c.removed AND NOT c.held AND c.problem='' AND c.missing_since IS NULL
               AND c.claim IS NULL AND (c.refresh_at IS NULL OR c.refresh_at>now())",
        )
        .bind::<Text, _>(id.to_string())
        .bind::<BigInt, _>(revision)
        .bind::<Text, _>(kind)
        .bind::<Integer, _>(i32::from(index) + 1)
        .get_result::<Self>(&mut *conn)
        .await
        .optional()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .ok_or(StatusCode::NOT_FOUND)
    }

    fn checked_extension(&self) -> Result<String, StatusCode> {
        let path = FilePath::new(&self.path);
        if !library::check_root(&self.root).is_some_and(|root| path.starts_with(root))
            || !media::same(&self.path, &self.fingerprint)
        {
            return Err(StatusCode::GONE);
        }
        Ok(path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase())
    }

    fn open_book(&self) -> Result<File, StatusCode> {
        let file = File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&self.path)
            .map_err(|_| StatusCode::GONE)?;
        let meta = file.metadata().map_err(|_| StatusCode::GONE)?;
        let (stamp, _) = self.fingerprint.rsplit_once(':').ok_or(StatusCode::GONE)?;
        if !meta.is_file() || stamp != media::version(&meta) {
            return Err(StatusCode::GONE);
        }
        Ok(file)
    }
}

async fn audio(
    State(db): State<Arc<Database>>,
    Path((id, revision)): Path<(String, i64)>,
    request: Request,
) -> Result<Response, StatusCode> {
    let item = Indexed::load(&db, &id, revision, "music", 0).await?;
    let (item, mime) = spawn_blocking(move || {
        let mime = music_mime(&item.checked_extension()?).ok_or(StatusCode::NOT_FOUND)?;
        Ok::<_, StatusCode>((item, mime))
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)??;
    stream_audio(&item, mime, request).await
}

async fn stream_audio(
    item: &Indexed,
    mime: &'static str,
    request: Request,
) -> Result<Response, StatusCode> {
    let mut response = media::range::original(&item.path, &item.fingerprint, None, request).await?;
    if response.status().is_success() {
        response
            .headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    }
    Ok(response)
}

async fn book(
    State(db): State<Arc<Database>>,
    Path((id, revision, section, index)): Path<(String, i64, String, u16)>,
) -> Result<Response, StatusCode> {
    let kind = match section.as_str() {
        "pages" => "comic",
        "chapters" => "novel",
        _ => return Err(StatusCode::NOT_FOUND),
    };
    // Limit concurrent decompression and text conversion. The worker owns the
    // permit even when a client navigates away before the read finishes.
    static READERS: Semaphore = Semaphore::const_new(2);
    let permit = READERS
        .acquire()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let item = Indexed::load(&db, &id, revision, kind, index).await?;
    spawn_blocking(move || {
        let _permit = permit;
        let ext = item.checked_extension()?;
        let response = match (kind, ext.as_str()) {
            ("comic", "cbz") => {
                let (mime, bytes) = books::page(item.open_book()?, &item.title)?;
                ([(header::CONTENT_TYPE, mime)], bytes).into_response()
            }
            ("novel", "txt" | "epub") => books::chapter(
                item.open_book()?,
                &ext,
                &item.title,
                index == 0,
                item.line,
                item.next_line,
            )?
            .into_response(),
            _ => return Err(StatusCode::NOT_FOUND),
        };
        if !media::same(&item.path, &item.fingerprint) {
            return Err(StatusCode::GONE);
        }
        Ok(response)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
}
