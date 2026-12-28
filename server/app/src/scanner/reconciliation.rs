use crate::db::{Result, invalid, offline};
use crate::media::files::{self, checked_exists};
use crate::{db, library, telemetry};
use diesel::sql_query;
use diesel::sql_types::{Array, BigInt, Bool, Integer, Nullable, Text};
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};

use super::{Config, Known, Lease};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

// Rename changes ctime. Match only a unique (device, inode, size, mtime)
// pair within this root. Never merge copies or infer identity from a title.
fn physical_key(fp: &str) -> Option<&str> {
    let (end, _) = fp.match_indices(':').nth(4)?;
    Some(&fp[..end])
}

pub(super) fn relocations(
    old: &HashMap<String, Known>,
    files: &[files::File],
) -> HashMap<String, String> {
    let mut unique = HashMap::new();
    for k in old.values() {
        if let Some(key) = physical_key(&k.fingerprint) {
            unique
                .entry(key)
                .and_modify(|v| *v = None)
                .or_insert(Some(&k.path));
        }
    }
    let mut counts = HashMap::new();
    for f in files {
        if let Some(key) = physical_key(&f.version) {
            *counts.entry(key).or_insert(0) += 1;
        }
    }
    let mut moves = HashMap::new();
    for f in files {
        if old.contains_key(&f.path) || f.bytes == 0 {
            continue;
        }
        if let Some(key) = physical_key(&f.version)
            && counts.get(key) == Some(&1)
            && let Some(Some(path)) = unique.get(key)
            && matches!(Path::new(path).symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
        {
            moves.insert(f.path.clone(), (*path).clone());
        }
    }
    moves
}

pub(super) async fn flush(
    pool: &db::Db,
    l: &Lease,
    root: &str,
    rules_version: i64,
    rows: &mut Vec<Value>,
) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let mut c = db::connection(pool).await?;
    let batch = serde_json::to_string(rows).map_err(offline)?;
    let n = c
        .transaction::<_, diesel::result::Error, _>(async |conn| {
            for row in rows.iter() {
                if let (Some(old), Some(fp), Some(new)) = (
                    row["previous"].as_str(),
                    row["previous_fp"].as_str(),
                    row["path"].as_str(),
                ) {
                    let updated = sql_query(include_str!("relocate.sql"))
                        .bind::<Text, _>(&l.library)
                        .bind::<Text, _>(old)
                        .bind::<Text, _>(new)
                        .bind::<Text, _>(fp)
                        .execute(conn)
                        .await?;
                    if updated != 1 {
                        return Err(diesel::result::Error::RollbackTransaction);
                    }
                }
            }
            let n = sql_query(include_str!("flush.sql"))
                .bind::<Text, _>(&l.id)
                .bind::<Text, _>(&l.token)
                .bind::<Text, _>(&l.library)
                .bind::<Text, _>(root)
                .bind::<Text, _>(&batch)
                .bind::<BigInt, _>(rules_version)
                .bind::<Bool, _>(crate::files::auto::organize_new())
                .execute(conn)
                .await?;
            if n != rows.len() {
                return Err(diesel::result::Error::RollbackTransaction);
            }
            queue_subtitles(conn, l, root, &batch, false).await?;
            Ok(n)
        })
        .await
        .map_err(|e| match e {
            diesel::result::Error::RollbackTransaction => {
                invalid("文件关联、扫描租约或规则已变化，请重新扫描")
            }
            other => offline(other),
        })?;
    telemetry::INGESTED.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
    rows.clear();
    Ok(())
}

// The caller holds the scan lease and changes the catalogue in this same
// transaction. A sidecar-only rescan may only revisit existing automatic jobs.
pub(super) async fn queue_subtitles(
    conn: &mut AsyncPgConnection,
    lease: &Lease,
    root: &str,
    batch: &str,
    recheck: bool,
) -> diesel::QueryResult<()> {
    if std::env::var("MYMEDIA_AUTO_CAPTION_REVIEW").as_deref() != Ok("1") {
        return Ok(());
    }
    sql_query(include_str!("subtitles.sql"))
        .bind::<Text, _>(&lease.id)
        .bind::<Text, _>(&lease.library)
        .bind::<Text, _>(root)
        .bind::<Text, _>(batch)
        .bind::<Bool, _>(library::auto_import_for(root))
        .bind::<Bool, _>(library::private_auto_captions(root))
        .bind::<Bool, _>(recheck)
        .execute(conn)
        .await?;
    Ok(())
}

#[derive(Default)]
pub(super) struct Missing {
    pub(super) absent: Vec<String>,
    pub(super) protected: Vec<String>,
}

pub(super) fn check_missing(
    root: &Path,
    known: HashMap<String, Known>,
    total: usize,
) -> Result<Missing> {
    let mut missing = Missing::default();
    for (path, k) in known {
        // Recheck every path, including previously held records. A rule
        // exclusion must not put unrelated, genuinely absent files on hold.
        if checked_exists(root, Path::new(&path), &k.fingerprint)? {
            missing.protected.push(k.id);
        } else {
            missing.absent.push(k.id);
        }
    }
    // A detached or unexpectedly empty root must not clear the library.
    if missing.absent.len() * 2 >= total {
        missing.protected.append(&mut missing.absent);
    }
    Ok(missing)
}

pub(super) async fn reconcile(
    pool: &db::Db,
    l: &Lease,
    cfg: &Config,
    missing: Missing,
    retry: Option<i32>,
) -> Result<()> {
    // Manual scans have already verified absence on the original device.
    // Watch events still need a grace period for moves and partial copies.
    sql_query("WITH valid AS (
        SELECT s.library_id,s.trigger_kind='manual' AS manual FROM mymedia.scan s JOIN mymedia.library l ON l.id=s.library_id
        WHERE s.id=$1::uuid AND s.lease=$2::uuid AND s.status='running' AND s.expires>now() AND l.rules_version=$3 FOR UPDATE OF s
    ), candidates AS (
        SELECT unnest($4::text[])::uuid AS id,false AS protect
        UNION ALL SELECT unnest($5::text[])::uuid,true
    ), gone AS (
        UPDATE mymedia.catalog c SET missing_since=COALESCE(c.missing_since,now()),held=x.protect,
          removed=NOT x.protect AND (v.manual OR coalesce(c.missing_since<now()-interval '30 seconds',false)),
          claim=NULL,revision=c.revision+1
        FROM valid v,candidates x
        WHERE c.library_id=v.library_id AND c.id=x.id AND NOT c.removed
          AND (c.missing_since IS NULL OR c.held<>x.protect OR
               (NOT x.protect AND (v.manual OR c.missing_since<now()-interval '30 seconds')))
        RETURNING c.removed,c.held
    ), next_scan AS (
        SELECT LEAST($6::integer, (SELECT 35 FROM gone WHERE NOT removed AND NOT held LIMIT 1)) delay
    )
    UPDATE mymedia.library SET dirty_at=LEAST(dirty_at,now()+delay * interval '1 second')
    FROM next_scan WHERE id IN(SELECT library_id FROM valid) AND delay IS NOT NULL")
        .bind::<Text,_>(&l.id).bind::<Text,_>(&l.token).bind::<BigInt,_>(cfg.rules_version)
        .bind::<Array<Text>,_>(missing.absent).bind::<Array<Text>,_>(missing.protected).bind::<Nullable<Integer>,_>(retry)
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    Ok(())
}
