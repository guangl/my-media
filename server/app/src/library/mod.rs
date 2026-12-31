use crate::infrastructure::db;
use crate::infrastructure::db::{PooledConn, Result, invalid, offline};
use crate::mymedia::v1::{CreateLibraryRequest, Library};
use connectrpc::ConnectError;
use diesel::sql_types::{Array, Bool, Text};
use diesel::{QueryableByName, sql_query};
use diesel_async::RunQueryDsl;
use media_organizer_core::naming::library_template;
use paths::validate;
pub use paths::{check_paths, check_root, directories};
use std::path::Path;

pub(crate) mod actresses;
pub(crate) mod catalog;
pub(crate) mod cron;
pub(crate) mod manage;
mod paths;
pub(crate) mod poster;
pub(crate) mod prefetch;
pub(crate) mod providers;
pub(crate) mod search;
pub(crate) mod storage;
#[cfg(test)]
#[path = "../../../tests/app/library/tests.rs"]
mod tests;

#[derive(QueryableByName)]
struct Id {
    #[diesel(sql_type=Text)]
    id: String,
}

#[derive(QueryableByName)]
struct LibraryRow {
    #[diesel(sql_type=Text)]
    cron: String,
    #[diesel(sql_type=Text)]
    naming: String,
    #[diesel(sql_type=Text)]
    next_scan: String,
    #[diesel(sql_type=Bool)]
    idle_only: bool,
    #[diesel(sql_type=Array<Text>)]
    unavailable: Vec<String>,
    #[diesel(sql_type=Text)]
    id: String,
    #[diesel(sql_type=Text)]
    name: String,
    #[diesel(sql_type=Text)]
    kind: String,
    #[diesel(sql_type=Text)]
    language: String,
    #[diesel(sql_type=Array<Text>)]
    roots: Vec<String>,
}

pub fn local_only(kind: &str) -> bool {
    metadata_providers::refresh::scan::local_only(kind)
}

pub(crate) fn non_video_enabled() -> bool {
    std::env::var("MYMEDIA_NON_VIDEO").as_deref() == Ok("1")
}

pub async fn create(db: &db::Db, r: CreateLibraryRequest) -> Result<String> {
    if r.name.trim().is_empty()
        || r.name.len() > 160
        || !local_only(&r.kind)
            && !matches!(
                r.kind.as_str(),
                "movie" | "series" | "anime" | "documentary"
            )
        || r.language.trim().is_empty()
        || r.language.len() > 32
    {
        return Err(invalid("请检查媒体库名称、类型和语言"));
    }
    if local_only(&r.kind) && !non_video_enabled() {
        return Err(invalid("当前仅开放电影、电视剧、番剧和纪录片建库"));
    }
    let naming = library_template(&r.kind);
    let source = metadata_providers::refresh::scan::library_source(&r.kind, &r.provider, true)
        .map_err(invalid)?;
    let paths = tokio::task::spawn_blocking(move || validate(r.roots))
        .await
        .map_err(offline)??;
    let mut c = db::connection(db).await?;
    let row = sql_query(
        "WITH created AS (
            INSERT INTO mymedia.library(name,kind,language,roots,provider,naming)
            VALUES($1,$2,$3,$4,$5,$6) RETURNING id
        ), event AS (
            INSERT INTO mymedia.outbox(event_id,object_id,revision,operation)
            SELECT gen_random_uuid(),id,1,'upsert' FROM created
        ), job AS (
            INSERT INTO mymedia.scan(library_id) SELECT id FROM created
        )
        SELECT id::text FROM created",
    )
    .bind::<Text, _>(r.name.trim())
    .bind::<Text, _>(r.kind)
    .bind::<Text, _>(r.language.trim())
    .bind::<Array<Text>, _>(paths)
    .bind::<Text, _>(source)
    .bind::<Text, _>(naming)
    .get_result::<Id>(&mut *c)
    .await
    .map_err(|e| match e {
        diesel::result::Error::DatabaseError(
            diesel::result::DatabaseErrorKind::UniqueViolation,
            _,
        ) => ConnectError::already_exists("媒体库名称已存在"),
        _ => offline(e),
    })?;
    Ok(row.id)
}

pub async fn list(mut c: PooledConn) -> Result<Vec<Library>> {
    let rows = sql_query(
        "SELECT id::text,name,kind,language,roots,cron,naming,COALESCE(next_scan::text,'') AS next_scan,idle_only,unavailable FROM mymedia.library WHERE NOT retired ORDER BY created_at,id",
    )
    .load::<LibraryRow>(&mut *c)
    .await
    .map_err(offline)?;
    Ok(rows
        .into_iter()
        .map(|r| Library {
            id: r.id,
            name: r.name,
            kind: r.kind,
            language: r.language,
            roots: r.roots,
            cron: r.cron,
            naming: r.naming,
            next_scan: r.next_scan,
            idle_only: r.idle_only,
            unavailable: r.unavailable,
            ..Default::default()
        })
        .collect())
}

pub(crate) fn auto_import() -> bool {
    std::env::var("MYMEDIA_AUTO_IMPORT").as_deref() == Ok("1")
}

// Subscription mounts opt in independently. Never infer ownership from a
// directory name or a marker reached through a symbolic link.
pub(crate) fn auto_import_for(root: &str) -> bool {
    auto_import()
        || (std::env::var("MYMEDIA_AUTO_CAPTION_REVIEW").as_deref() == Ok("1")
            && subscription_root(Path::new(root)))
}

pub(crate) fn private_auto_captions(root: &str) -> bool {
    std::env::var("MYMEDIA_PRIVATE_AUTO_CAPTIONS").as_deref() == Ok("1")
        && subscription_root(Path::new(root))
}

pub(crate) fn subscription_root(root: &Path) -> bool {
    if !root.is_absolute() || !root.is_dir() || !root.canonicalize().is_ok_and(|p| p == root) {
        return false;
    }
    let mut value = [0u8; 1];
    (rustix::fs::getxattr(root, "user.media-subscriptions-root", &mut value[..]) == Ok(1)
        && value == *b"1")
        || root
            .join(".media-subscriptions-root")
            .symlink_metadata()
            .is_ok_and(|meta| meta.is_file())
}
