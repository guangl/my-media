use super::comparison;
use crate::{
    db::{self, Result, invalid, offline},
    library, scanner,
    viewing::Data,
};
use diesel::{
    sql_query,
    sql_types::{BigInt, Text},
};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::OpenOptions,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};
use tokio::sync::Semaphore;

static HASHER: Semaphore = Semaphore::const_new(1);
#[derive(Deserialize)]
pub(crate) struct Page {
    #[serde(default)]
    offset: u32,
}
pub(crate) async fn report(c: &mut db::Conn, id: &str, page: Page) -> Result<Value> {
    let row = sql_query(include_str!("duplicates.sql"))
        .bind::<Text, _>(id)
        .bind::<BigInt, _>(i64::from(page.offset))
        .get_result::<Data>(c)
        .await
        .map_err(offline)?;
    serde_json::from_str(&row.data).map_err(offline)
}

#[derive(Deserialize)]
struct Pending {
    id: String,
    root: String,
    path: String,
    fingerprint: String,
}
fn digest(file: &Pending) -> Option<(String, i64, i64)> {
    let path = Path::new(&file.path);
    if !path.starts_with(library::check_root(&file.root)?)
        || !scanner::same(&file.path, &file.fingerprint)
    {
        return None;
    }
    let mut reader = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .ok()?;
    let before = reader.metadata().ok()?;
    if !before.is_file() || file.fingerprint.rsplit_once(':')?.0 != scanner::version(&before) {
        return None;
    }
    let mut hasher = blake3::Hasher::new();
    if std::io::copy(&mut reader, &mut hasher).ok()? != before.len()
        || !scanner::same(&file.path, &file.fingerprint)
        || scanner::version(&reader.metadata().ok()?) != scanner::version(&before)
    {
        return None;
    }
    Some((
        hasher.finalize().to_hex().to_string(),
        i64::try_from(before.nlink()).ok()?,
        i64::try_from(before.blocks().checked_mul(512)?).ok()?,
    ))
}

// One file per request. A disconnected browser can resume from the last verified digest.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    #[serde(default)]
    sample: bool,
    ignore: Option<bool>,
    series: Option<String>,
    year: Option<String>,
}
pub(crate) async fn next(pool: &db::Db, id: &str, request: Request) -> Result<Value> {
    if let Some(ignore) = request.ignore {
        let series = request
            .series
            .filter(|s| !s.is_empty())
            .ok_or_else(|| invalid("缺少作品名"))?;
        let year = request.year.ok_or_else(|| invalid("缺少年份"))?;
        let sql = if ignore {
            "INSERT INTO mymedia.duplicate_ignore SELECT library_id,series,year FROM mymedia.review_file WHERE library_id=$1::uuid AND series=$2 AND year=$3 LIMIT 1 ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM mymedia.duplicate_ignore WHERE library_id=$1::uuid AND series=$2 AND year=$3"
        };
        sql_query(sql)
            .bind::<Text, _>(id)
            .bind::<Text, _>(series)
            .bind::<Text, _>(year)
            .execute(&mut db::connection(pool).await?)
            .await
            .map_err(offline)?;
        return Ok(json!({"done":true}));
    }
    let lease = HASHER
        .try_acquire()
        .map_err(|_| invalid("正在校验其他文件"))?;
    if request.sample {
        return comparison::next(pool, id).await;
    }
    let pending=sql_query("SELECT row_to_json(q)::text data FROM (
 SELECT id,root,path,fingerprint FROM mymedia.review_file WHERE library_id=$1::uuid AND digest IS NULL ORDER BY id LIMIT 1) q")
 .bind::<Text,_>(id).load::<Data>(&mut db::connection(pool).await?).await.map_err(offline)?;
    let Some(row) = pending.into_iter().next() else {
        return Ok(json!({"done":true}));
    };
    let file: Pending = serde_json::from_str(&row.data).map_err(offline)?;
    let (file, result) = tokio::task::spawn_blocking(move || {
        let _lease = lease;
        let result = digest(&file);
        (file, result)
    })
    .await
    .map_err(offline)?;
    let (digest, links, allocated) =
        result.ok_or_else(|| invalid("文件已变化或读取失败，请重新扫描媒体库"))?;
    let count=sql_query("INSERT INTO mymedia.file_digest(item_id,fingerprint,digest,links,allocated)
 SELECT id,fingerprint,$3,$4,$5 FROM mymedia.review_file WHERE id=$1::uuid AND fingerprint=$2
 ON CONFLICT(item_id) DO UPDATE SET fingerprint=excluded.fingerprint,digest=excluded.digest,links=excluded.links,allocated=excluded.allocated")
 .bind::<Text,_>(file.id).bind::<Text,_>(file.fingerprint).bind::<Text,_>(digest).bind::<BigInt,_>(links).bind::<BigInt,_>(allocated)
 .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    if count != 1 {
        return Err(invalid("校验时文件已变化，请重试"));
    }
    Ok(json!({"done":false}))
}
