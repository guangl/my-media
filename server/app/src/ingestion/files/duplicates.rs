use super::{comparison, organizer};
use crate::{infrastructure::db::Database, infrastructure::telemetry};
use crate::{
    infrastructure::db::ValueRow,
    infrastructure::db::{self, Result, invalid, offline},
    infrastructure::resources,
    library, media,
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
pub(crate) async fn report(pool: &db::Db, id: &str, page: Page) -> Result<Value> {
    let (rows,ignored)=db::connection(pool).await?.build_transaction().read_only().repeatable_read()
        .run::<_,diesel::result::Error,_>(async |c| {
            let mut rows=sql_query(crate::infrastructure::db::projection::render(include_str!("duplicates.sql"))).bind::<Text,_>(id)
                .bind::<BigInt,_>(i64::from(page.offset)).load::<ValueRow>(c).await?;
            db::probe::load(c,&mut rows).await?;
            let ignored=sql_query("SELECT series,year FROM mymedia.duplicate_ignore WHERE library_id=$1::uuid ORDER BY series,year")
                .bind::<Text,_>(id).load::<ValueRow>(c).await?;
            Ok((rows,ignored))
        }).await.map_err(offline)?;
    let mut report = json!({"ignored":ValueRow::list(ignored)});
    let mut groups: Vec<Value> = Vec::new();
    let mut previous = None;
    for mut row in rows {
        let info = row.media_info();
        let file = row.data.as_object_mut().unwrap();
        for name in ["pending", "samples", "failed", "total"] {
            report[name] = file.remove(name).unwrap();
        }
        let Some(seq) = file.remove("seq").and_then(|v| v.as_i64()) else {
            continue;
        };
        let kind = file.remove("kind");
        let label = file.remove("label");
        if previous != Some(seq) {
            groups.push(json!({"kind":kind,"label":label,"files":[]}));
            previous = Some(seq);
        }
        row.data["info"] = info;
        groups.last_mut().unwrap()["files"]
            .as_array_mut()
            .unwrap()
            .push(row.data);
    }
    organizer::analyze(&mut groups).await?;
    report["groups"] = Value::Array(groups);
    Ok(report)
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
    let pending=sql_query("SELECT q.* FROM (
 SELECT id,root,path,fingerprint FROM mymedia.review_file WHERE library_id=$1::uuid AND digest IS NULL ORDER BY id LIMIT 1) q")
 .bind::<Text,_>(id).load::<ValueRow>(&mut *db::connection(pool).await?).await.map_err(offline)?;
    let Some(row) = pending.into_iter().next() else {
        return Ok(json!({"done":true}));
    };
    verify(
        pool,
        lease,
        serde_json::from_value(row.data).map_err(offline)?,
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
 SELECT id,library_id,split_part(fingerprint,':',3) AS bytes FROM mymedia.catalog_item
 WHERE NOT removed AND NOT held AND missing_since IS NULL AND id>coalesce(nullif($1,'')::uuid,'00000000-0000-0000-0000-000000000000'::uuid) ORDER BY id LIMIT 128
), matches AS MATERIALIZED (
 SELECT b.id FROM batch b CROSS JOIN LATERAL (SELECT 1 FROM mymedia.catalog_item x WHERE x.library_id=b.library_id AND x.id<>b.id AND NOT x.removed AND NOT x.held AND x.missing_since IS NULL AND split_part(x.fingerprint,':',3)=b.bytes LIMIT 1) other)
SELECT (SELECT max_id.id FROM batch max_id ORDER BY id DESC LIMIT 1) AS last,
       f.id,f.root,f.path,f.fingerprint
FROM (SELECT 1) anchor LEFT JOIN (
 SELECT f.id,f.root,f.path,f.fingerprint FROM matches m
 JOIN mymedia.review_file f ON f.id=m.id JOIN mymedia.library l ON l.id=f.library_id
 WHERE f.digest IS NULL AND f.problem='' AND NOT(f.root=ANY(l.unavailable))
 ORDER BY f.id LIMIT 1
) f ON true").bind::<Text,_>(&cursor).get_result::<ValueRow>(&mut *conn).await;
        drop(conn);
        cursor.clear();
        let Ok(row) = pending else { continue };
        if row.data["id"].is_null() {
            cursor = row.data["last"].as_str().unwrap_or_default().to_owned();
            continue;
        }
        let Ok(file) = serde_json::from_value::<Pending>(row.data) else {
            continue;
        };
        cursor.clone_from(&file.id);
        let _ = verify(pool, lease, file, true).await;
    }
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
