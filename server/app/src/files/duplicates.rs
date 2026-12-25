use super::comparison;
use crate::{db::Database, telemetry};
use crate::{
    db::TextRow,
    db::{self, Result, invalid, offline},
    library, media, resources,
};
use diesel::{
    sql_query,
    sql_types::{BigInt, Text},
};
use diesel_async::RunQueryDsl;
use media_organizer_core::assess;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    fs::OpenOptions,
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    sync::{Arc, atomic::Ordering::Relaxed},
    thread,
    time::Duration,
};
use tokio::sync::{Semaphore, SemaphorePermit};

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
        .get_result::<TextRow>(c)
        .await
        .map_err(offline)?;
    let mut report: Value = serde_json::from_str(&row.data).map_err(offline)?;
    if let Some(groups) = report["groups"].as_array_mut() {
        for group in groups {
            assess(group);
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
// The caller runs on a blocking worker. Recheck between chunks so a new
// seek can interrupt a long read without starving the hash indefinitely.
pub(super) fn hash_contents(
    mut reader: impl Read,
    mut bytes: u64,
    mut yield_io: impl FnMut(),
) -> io::Result<blake3::Hash> {
    const CHUNK: u64 = 512 * 1024;
    let mut buffer = vec![0; bytes.min(CHUNK) as usize];
    let mut hasher = blake3::Hasher::new();
    while bytes > 0 {
        yield_io();
        let count = bytes.min(CHUNK) as usize;
        reader.read_exact(&mut buffer[..count])?;
        hasher.update(&buffer[..count]);
        bytes -= count as u64;
    }
    Ok(hasher.finalize())
}

fn digest(file: &Pending, background: bool) -> Option<(String, i64, i64)> {
    let path = Path::new(&file.path);
    if !path.starts_with(library::check_root(&file.root)?)
        || !media::same(&file.path, &file.fingerprint)
    {
        return None;
    }
    let reader = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .ok()?;
    let before = reader.metadata().ok()?;
    if !before.is_file() || file.fingerprint.rsplit_once(':')?.0 != media::version(&before) {
        return None;
    }
    telemetry::HASHES.fetch_add(1, Relaxed);
    let mut reader = IdleReader(reader, background);
    let hash = hash_contents(&mut reader, before.len(), || {
        let delay = if background {
            Duration::from_millis(12)
        } else {
            resources::interactive_delay()
        };
        if !delay.is_zero() {
            thread::sleep(delay);
        }
    })
    .ok()?;
    if !media::same(&file.path, &file.fingerprint)
        || media::version(&reader.0.metadata().ok()?) != media::version(&before)
    {
        return None;
    }
    Some((
        hash.to_hex().to_string(),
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
 .bind::<Text,_>(id).load::<TextRow>(&mut db::connection(pool).await?).await.map_err(offline)?;
    let Some(row) = pending.into_iter().next() else {
        return Ok(json!({"done":true}));
    };
    verify(
        pool,
        lease,
        serde_json::from_str(&row.data).map_err(offline)?,
        false,
    )
    .await
}

pub(crate) async fn worker(database: Arc<Database>) {
    let mut cursor = String::new();
    loop {
        tokio::time::sleep(Duration::from_secs(if cursor.is_empty() { 60 } else { 5 })).await;
        if busy() {
            continue;
        }
        let Ok(pool) = database.ready().await else {
            continue;
        };
        let Ok(lease) = HASHER.try_acquire() else {
            continue;
        };
        let Ok(mut conn) = db::connection(pool).await else {
            continue;
        };
        // Bound each pass even when no files share a size. Resume after a failed read too.
        let pending=sql_query("WITH batch AS MATERIALIZED (
 SELECT id,library_id,split_part(fingerprint,':',3) AS bytes FROM mymedia.catalog
 WHERE NOT removed AND NOT held AND missing_since IS NULL AND id>coalesce(nullif($1,'')::uuid,'00000000-0000-0000-0000-000000000000'::uuid) ORDER BY id LIMIT 128
), matches AS MATERIALIZED (
 SELECT b.id FROM batch b CROSS JOIN LATERAL (SELECT 1 FROM mymedia.catalog x WHERE x.library_id=b.library_id AND x.id<>b.id AND NOT x.removed AND NOT x.held AND x.missing_since IS NULL AND split_part(x.fingerprint,':',3)=b.bytes LIMIT 1) other)
SELECT json_build_object('last',(SELECT id FROM batch ORDER BY id DESC LIMIT 1),'file',(SELECT row_to_json(file) FROM matches m CROSS JOIN LATERAL (SELECT f.id,f.root,f.path,f.fingerprint FROM mymedia.review_file f JOIN mymedia.library l ON l.id=f.library_id WHERE f.id=m.id AND f.digest IS NULL AND f.problem='' AND NOT(f.root=ANY(l.unavailable)) LIMIT 1) file ORDER BY m.id LIMIT 1))::text data").bind::<Text,_>(&cursor).get_result::<TextRow>(&mut conn).await;
        drop(conn);
        cursor.clear();
        let Some(batch) = pending
            .ok()
            .and_then(|r| serde_json::from_str::<Candidates>(&r.data).ok())
        else {
            continue;
        };
        let Some(file) = batch.file else {
            cursor = batch.last.unwrap_or_default();
            continue;
        };
        cursor.clone_from(&file.id);
        let _ = verify(pool, lease, file, true).await;
    }
}

#[derive(Deserialize)]
struct Candidates {
    last: Option<String>,
    file: Option<Pending>,
}

fn busy() -> bool {
    resources::playback_active() || telemetry::ACTIVE.load(Relaxed) > 0
}

struct IdleReader(std::fs::File, bool);
impl Read for IdleReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.1 && busy() {
            return Err(io::Error::other("media in use"));
        }
        self.0.read(buf)
    }
}

async fn verify(
    pool: &db::Db,
    lease: SemaphorePermit<'static>,
    file: Pending,
    background: bool,
) -> Result<Value> {
    let (file, result) = tokio::task::spawn_blocking(move || {
        let _lease = lease;
        let result = digest(&file, background);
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
