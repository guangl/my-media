use crate::{
    db::{self, Result, invalid, offline},
    library, metrics, scanner,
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
    collections::{BTreeSet, HashMap},
    fs::OpenOptions,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    sync::atomic::Ordering::Relaxed,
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
    let mut report: Value = serde_json::from_str(&row.data).map_err(offline)?;
    if let Some(groups) = report["groups"].as_array_mut() {
        for group in groups {
            if let Some(files) = group["files"].as_array_mut() {
                compare_tracks(files);
            }
        }
    }
    Ok(report)
}

// Group-local evidence only. A digest covers the container but not external
// subtitles. Absence of a label never guarantees that a track is redundant.
pub(super) fn compare_tracks(files: &mut [Value]) {
    let inventories: Vec<_> = files
        .iter()
        .map(|file| {
            let info = &file["info"];
            let mut labels = BTreeSet::new();
            if let Some(tracks) = info["trackLabels"].as_array() {
                labels.extend(tracks.iter().filter_map(Value::as_str).map(str::to_owned));
            }
            if let Some(lang) = info["sidecar"].as_str() {
                labels.insert(
                    match lang {
                        "yes" => "外挂中文字幕",
                        "no" => "外挂非中文字幕",
                        _ => "外挂字幕（语言未知）",
                    }
                    .to_owned(),
                );
            }
            labels
        })
        .collect();
    let mut counts = HashMap::new();
    for label in inventories.iter().flatten() {
        *counts.entry(label).or_insert(0usize) += 1;
    }
    for (file, labels) in files.iter_mut().zip(&inventories) {
        let mut warnings = Vec::new();
        if !file["info"]["trackLabels"].is_array() {
            warnings.push("缺少轨道明细，请先核对原文件".to_owned());
        }
        for label in labels {
            if counts[label] == 1 {
                warnings.push(format!("本组仅此文件标有{label}"));
            }
        }
        file["warnings"] = json!(warnings);
    }
}

#[derive(Deserialize)]
struct Pending {
    id: String,
    root: String,
    path: String,
    fingerprint: String,
}
fn digest(file: &Pending) -> Option<(String, i64)> {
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
    metrics::HASHES.fetch_add(1, Relaxed);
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
    ))
}

// One file per request. A disconnected browser can resume from the last verified digest.
pub(crate) async fn next(pool: &db::Db, id: &str) -> Result<Value> {
    let lease = HASHER
        .try_acquire()
        .map_err(|_| invalid("正在校验其他文件"))?;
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
    let (digest, links) =
        result.ok_or_else(|| invalid("文件已变化或读取失败，请重新扫描媒体库"))?;
    let count=sql_query("INSERT INTO mymedia.file_digest(item_id,fingerprint,digest,links)
 SELECT id,fingerprint,$3,$4 FROM mymedia.review_file WHERE id=$1::uuid AND fingerprint=$2
 ON CONFLICT(item_id) DO UPDATE SET fingerprint=excluded.fingerprint,digest=excluded.digest,links=excluded.links")
 .bind::<Text,_>(file.id).bind::<Text,_>(file.fingerprint).bind::<Text,_>(digest).bind::<BigInt,_>(links)
 .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    if count != 1 {
        return Err(invalid("校验时文件已变化，请重试"));
    }
    Ok(json!({"done":false}))
}
