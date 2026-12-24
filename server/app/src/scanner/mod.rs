use crate::db::{Result, invalid, offline};
use crate::mymedia::v1::{FieldValue, ScanRulesRequest, ScanRulesResponse};
use crate::{db, library, metadata, metrics, playback, services};
use diesel::sql_types::{Array, BigInt, Bool, Text};
use diesel::{QueryableByName, sql_query};
use diesel_async::{AsyncConnection, RunQueryDsl};
pub(crate) use files::video_extension;
use files::{Rules, checked_exists, current, walk};
pub use files::{same, version};
use futures_util::{StreamExt, stream};
use identify::identify;
pub(crate) use imports::simplified;
pub use monitor::monitor;
use probe::{below, probe};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;
use tokio::sync::watch;

pub(crate) mod captions;
mod contents;
pub(crate) mod discs;
mod files;
mod identify;
mod imports;
mod monitor;
pub(crate) mod probe;
#[cfg(test)]
mod tests;
mod tracks;

#[derive(QueryableByName)]
struct Config {
    #[diesel(sql_type=Text)]
    kind: String,
    #[diesel(sql_type=Text)]
    provider: String,
    #[diesel(sql_type=Text)]
    rules: String,
    #[diesel(sql_type=BigInt)]
    rules_version: i64,
    #[diesel(sql_type=Array<Text>)]
    roots: Vec<String>,
}

async fn config(pool: &db::Db, id: &str) -> Result<Config> {
    sql_query("SELECT kind,provider,rules::text,rules_version,roots FROM mymedia.library WHERE id=$1::uuid AND NOT retired")
    .bind::<Text,_>(id).get_result(&mut db::connection(pool).await?).await.map_err(|_|invalid("媒体库不存在"))
}

fn settings(cfg: &Config, id: &str) -> Result<ScanRulesRequest> {
    let mut r: ScanRulesRequest = serde_json::from_str(&cfg.rules).map_err(offline)?;
    r.provider = cfg.provider.clone();
    r.library_id = id.into();
    if cfg.rules == "{}" {
        r.watch = true
    }
    Ok(r)
}

#[derive(QueryableByName)]
struct Known {
    #[diesel(sql_type=Text)]
    file_id: String,
    #[diesel(sql_type=Text)]
    id: String,
    #[diesel(sql_type=Text)]
    path: String,
    #[diesel(sql_type=Text)]
    fingerprint: String,
    #[diesel(sql_type=Bool)]
    missing: bool,
    #[diesel(sql_type=Bool)]
    retry_probe: bool,
}

#[derive(QueryableByName)]
struct Short {
    #[diesel(sql_type=Text)]
    path: String,
    #[diesel(sql_type=Text)]
    fingerprint: String,
}

pub async fn rules(pool: &db::Db, mut r: ScanRulesRequest) -> Result<ScanRulesResponse> {
    let cfg = config(pool, &r.library_id).await?;
    let mut reply = ScanRulesResponse::default();
    match r.action.as_str() {
        "get" => {
            r = settings(&cfg, &r.library_id)?;
        }
        "save" => {
            if library::local_only(&cfg.kind) && r.provider != "local" {
                return Err(invalid("此媒体库仅支持本地识别"));
            }
            Rules::parse(&r)?;
            if r.provider != "auto" {
                metadata::provider(&r.provider)?;
            }
            r.action.clear();
            r.after.clear();
            let mut c = db::connection(pool).await?;
            sql_query("WITH updated AS (UPDATE mymedia.library SET provider=$2,rules=$3::jsonb,rules_version=rules_version+1,dirty_at=now() WHERE id=$1::uuid RETURNING id)
            UPDATE mymedia.catalog SET provider=CASE WHEN external_id='' THEN $2 ELSE provider END,
            refresh_at=CASE WHEN problem='' AND library_id NOT IN (SELECT id FROM mymedia.library WHERE kind IN ('music','novel','comic')) THEN now() END,claim=NULL,revision=revision+1
            WHERE library_id IN (SELECT id FROM updated) AND NOT removed AND ((external_id='' AND provider<>$2) OR $4)")
                .bind::<Text,_>(&r.library_id).bind::<Text,_>(&r.provider).bind::<Text,_>(serde_json::to_string(&r).map_err(offline)?)
                .bind::<Bool,_>(settings(&cfg,&r.library_id)?.refresh_days!=r.refresh_days).execute(&mut c).await.map_err(offline)?;
        }
        "preview" => {
            let downloading = services::downloads(pool).await?;
            let mut rows = Vec::new();
            for root in cfg.roots {
                let (tx, _rx) = watch::channel((0, 0));
                let w = walk(&root, &cfg.kind, &r, tx).await?;
                reply.excluded += w.skip.len() as u32;
                rows.extend(w.skip);
                for f in w.files {
                    let reason = if downloading
                        .iter()
                        .any(|p| Path::new(&f.path).starts_with(p))
                    {
                        reply.excluded += 1;
                        "下载中"
                    } else if r.min_seconds > 0
                        && !matches!(cfg.kind.as_str(), "novel" | "comic")
                        && below(probe(&f, cfg.kind == "music").await.2, r.min_seconds)
                    {
                        reply.excluded += 1;
                        "低于最小时长"
                    } else {
                        reply.included += 1;
                        "纳入扫描"
                    };
                    rows.push((f.path, reason.into()));
                }
            }
            rows.sort_unstable();
            for (key, value) in rows.into_iter().filter(|(k, _)| k > &r.after).take(101) {
                if reply.preview.len() == 100 {
                    reply.next = reply.preview.last().unwrap().key.clone();
                    break;
                }
                reply.preview.push(FieldValue {
                    key,
                    value,
                    ..Default::default()
                })
            }
        }
        _ => return Err(invalid("未知规则操作")),
    }
    reply.rules = Some(r).into();
    Ok(reply)
}

pub struct Lease {
    pub id: String,
    pub token: String,
    pub library: String,
}

// Rename changes ctime. Match only a unique (device, inode, size, mtime)
// pair within this root. Never merge copies or infer identity from a title.
fn physical_key(fp: &str) -> Option<&str> {
    let (end, _) = fp.match_indices(':').nth(4)?;
    Some(&fp[..end])
}

fn relocations(old: &HashMap<String, Known>, files: &[files::File]) -> HashMap<String, String> {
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

async fn flush(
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
            if std::env::var("MYMEDIA_AUTO_CAPTION_REVIEW").as_deref()==Ok("1") {
                sql_query("INSERT INTO mymedia.subtitle_job(item_id,version,status,review)
                  SELECT f.id,f.fingerprint,'queued',true FROM jsonb_to_recordset($2::jsonb) b(path text)
                  JOIN mymedia.review_file f ON f.library_id=$1::uuid AND f.path=b.path
                  WHERE f.problem='' AND f.media_info->>'captionReview' IS NULL
                  AND coalesce(f.media_info->>'chinese','')<>'yes'
                  AND coalesce(f.media_info->>'sidecar','no')<>'yes'
                  ORDER BY f.id ON CONFLICT(item_id) DO UPDATE SET status='queued',review=true,
                   version=excluded.version,updated=now(),lease=NULL,stage='',detail='',digest=NULL,attempt=0
                  WHERE mymedia.subtitle_job.version<>excluded.version")
                   .bind::<Text,_>(&l.library).bind::<Text,_>(&batch).execute(conn).await?;
            }
            Ok(n)
        })
        .await
        .map_err(|e| match e {
            diesel::result::Error::RollbackTransaction => {
                invalid("文件关联、扫描租约或规则已变化，请重新扫描")
            }
            other => offline(other),
        })?;
    metrics::INGESTED.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
    rows.clear();
    Ok(())
}

#[derive(Default)]
struct Missing {
    absent: Vec<String>,
    protected: Vec<String>,
}

fn check_missing(root: &Path, known: HashMap<String, Known>, total: usize) -> Result<Missing> {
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

async fn reconcile(
    pool: &db::Db,
    l: &Lease,
    cfg: &Config,
    missing: Missing,
    again: bool,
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
    )
    UPDATE mymedia.library SET dirty_at=LEAST(dirty_at,now()+CASE WHEN $6 THEN interval '5 seconds' ELSE interval '35 seconds' END)
    WHERE id IN(SELECT library_id FROM valid) AND ($6 OR EXISTS(SELECT FROM gone WHERE NOT removed AND NOT held))")
        .bind::<Text,_>(&l.id).bind::<Text,_>(&l.token).bind::<BigInt,_>(cfg.rules_version)
        .bind::<Array<Text>,_>(missing.absent).bind::<Array<Text>,_>(missing.protected).bind::<Bool,_>(again)
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    Ok(())
}

pub async fn scan(
    pool: &db::Db,
    l: Lease,
    root: String,
    tx: watch::Sender<(i32, i32)>,
) -> Result<i32> {
    let cfg = config(pool, &l.library).await?;
    let r = settings(&cfg, &l.library)?;
    let mut w = walk(&root, &cfg.kind, &r, tx.clone()).await?;
    let mut known=sql_query("SELECT id::text,coalesce(files.file_id,'') AS file_id,path,fingerprint,missing_since IS NOT NULL AS missing,(problem=$3 OR media_info IS NULL OR
          (problem='' AND media_info ? 'video' AND NOT media_info ? 'fileBytes') OR
          (problem='缺少音频轨' AND lower(path) LIKE '%.m2v') OR
          (problem='' AND media_info->'tracks' @? '$[*] ? (@.kind == \"audio\" && !exists(@.profile) && (@.codec == \"eac3\" || @.codec == \"truehd\" || @.title like_regex \"atmos\" flag \"i\"))') IS TRUE) AS retry_probe FROM mymedia.catalog
          LEFT JOIN (SELECT e.media_id,f.id::text AS file_id FROM mymedia.edition e JOIN mymedia.media_file f ON f.edition_id=e.id) files ON files.media_id=catalog.id
          WHERE library_id=$1::uuid AND root=$2 AND (NOT removed OR EXISTS(SELECT FROM mymedia.hidden_work h WHERE h.identity=mymedia.work_key(catalog.library_id,series,year,id)))")
        .bind::<Text,_>(&l.library).bind::<Text,_>(&root).bind::<Text,_>(probe::TRANSIENT).load::<Known>(&mut db::connection(pool).await?).await.map_err(offline)?
        .into_iter().map(|k|(k.path.clone(),k)).collect::<HashMap<_,_>>();
    let short = if r.min_seconds > 0 {
        sql_query(
            "SELECT path,fingerprint FROM mymedia.short_file WHERE library_id=$1::uuid AND root=$2",
        )
        .bind::<Text, _>(&l.library)
        .bind::<Text, _>(&root)
        .load::<Short>(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?
        .into_iter()
        .map(|k| (k.path, k.fingerprint))
        .collect::<HashMap<_, _>>()
    } else {
        HashMap::new()
    };
    let moves = relocations(&known, &w.files);
    if !library::local_only(&cfg.kind)
        && let Some(base) = captions::managed_root(false)
    {
        let mut status = w.captions;
        let ids: Vec<_> = w
            .files
            .iter()
            .filter_map(|f| {
                let old = known.get(moves.get(&f.path).unwrap_or(&f.path))?;
                Some((f.path.clone(), old.file_id.clone()))
            })
            .collect();
        w.captions = tokio::task::spawn_blocking(move || {
            for (path, id) in ids {
                if let Some(dir) = captions::managed_dir(&base, &id, false) {
                    captions::merge_managed(&mut status, &path, &dir);
                }
            }
            status
        })
        .await
        .map_err(offline)?;
    }
    let total = known.len();
    let mut count = 0;
    let mut rows = vec![];
    let mut changed = vec![];
    for f in w.files {
        if short
            .get(&f.path)
            .is_some_and(|fp| *fp == format!("{}:{}", f.version, r.min_seconds))
        {
            continue;
        }
        if known.get(&f.path).is_some_and(|k| {
            !k.missing
                && !k.retry_probe
                && k.fingerprint == format!("{}:{}", f.version, r.min_seconds)
        }) {
            known.remove(&f.path);
            count += 1;
        } else {
            changed.push(f)
        }
    }
    let unchanged = count;
    tx.send_replace((count, unchanged));
    // Two observations across a quiet interval, shared by the whole batch.
    if changed.iter().any(|f| f.bytes != 0) {
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    let downloading = if changed.is_empty() {
        vec![]
    } else {
        services::downloads(pool)
            .await
            .map_err(|_| invalid("下载器不可用，暂缓检查新文件"))?
    };
    let mut again = false;
    // Probe ahead within one root. Keep catalog commits in traversal order.
    static DURING_PLAYBACK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let kind = &cfg.kind;
    let lanes = if library::local_only(kind) {
        1
    } else {
        *probe::LANES
    };
    let downloading = &downloading;
    let mut inspections = stream::iter(changed)
        .map(|f| async move {
            let _guard = if playback::active() {
                let guard = DURING_PLAYBACK.lock().await;
                tokio::time::sleep(Duration::from_millis(150)).await;
                Some(guard)
            } else {
                None
            };
            if downloading
                .iter()
                .any(|p| Path::new(&f.path).starts_with(p))
                || !current(&f)
            {
                return (f, None);
            }
            let result = contents::inspect(&f, kind).await;
            (f, Some(result))
        })
        .buffered(lanes);
    while let Some((f, inspected)) = inspections.next().await {
        let Some((problem, info, seconds, contents, mut media_info)) = inspected else {
            known.remove(&f.path);
            again = true;
            continue;
        };
        // New files and probe backfills must publish the track inventory in
        // the same write. Only standalone sidecar changes need another revision.
        if !library::local_only(&cfg.kind)
            && let Some(lang) = w.captions.get(&f.path)
        {
            media_info["sidecar"] = json!(lang);
        }
        if !current(&f) {
            known.remove(&f.path);
            again = true;
            continue;
        }
        if below(seconds, r.min_seconds) {
            sql_query("INSERT INTO mymedia.short_file(library_id,root,path,fingerprint) VALUES($1::uuid,$2,$3,$4)
              ON CONFLICT(library_id,path) DO UPDATE SET fingerprint=excluded.fingerprint,root=excluded.root")
            .bind::<Text,_>(&l.library).bind::<Text,_>(&root).bind::<Text,_>(&f.path)
            .bind::<Text,_>(format!("{}:{}",f.version,r.min_seconds))
            .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
            continue;
        }
        known.remove(&f.path);
        let (title, season, episode, year) = if library::local_only(&cfg.kind) {
            (
                Path::new(&f.path)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                String::new(),
                String::new(),
                String::new(),
            )
        } else {
            identify(Path::new(&f.path), Path::new(&root), &cfg.kind)
        };
        let previous = moves.get(&f.path);
        let previous_fp = previous
            .and_then(|p| known.remove(p))
            .map(|k| k.fingerprint);
        let large = contents.len() > 100;
        rows.push(json!({"previous":previous,"previous_fp":previous_fp,"path":f.path,"fp":format!("{}:{}",f.version,r.min_seconds),"title":title,"season":season,"episode":episode,"year":year,"problem":problem,"info":info,"contents":contents,"media_info":media_info}));
        count += 1;
        tx.send_replace((count, unchanged));
        if rows.len() >= 64 || count == 1 || large {
            flush(pool, &l, &root, cfg.rules_version, &mut rows).await?
        }
    }
    flush(pool, &l, &root, cfg.rules_version, &mut rows).await?;
    if library::check_root(&root).is_none() {
        return Err(invalid("目录已离线"));
    }
    let scan_root = root.clone();
    let missing =
        tokio::task::spawn_blocking(move || check_missing(Path::new(&scan_root), known, total))
            .await
            .map_err(offline)??;
    if !library::local_only(&cfg.kind) {
        sql_query("WITH active AS (SELECT 1 FROM mymedia.scan s JOIN mymedia.library l ON l.id=s.library_id
             WHERE s.id=$1::uuid AND s.lease=$2::uuid AND s.status='running' AND s.expires>now()
             AND l.rules_version=$6 AND s.library_id=$3::uuid FOR UPDATE OF s FOR SHARE OF l)
           UPDATE mymedia.catalog c SET revision=revision+1,claim=NULL,claimed_until=NULL,
             media_info=CASE WHEN $5::jsonb ? path
              THEN media_info||jsonb_build_object('sidecar',$5::jsonb->>path) ELSE media_info-'sidecar' END
           FROM active WHERE c.library_id=$3::uuid AND root=$4 AND NOT removed
             AND media_info->>'sidecar' IS DISTINCT FROM $5::jsonb->>path")
          .bind::<Text,_>(&l.id).bind::<Text,_>(&l.token).bind::<Text,_>(&l.library)
          .bind::<Text,_>(&root).bind::<Text,_>(json!(w.captions).to_string()).bind::<BigInt,_>(cfg.rules_version)
          .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    }
    if crate::files::auto::auto_import() && !library::local_only(&cfg.kind) && !w.imports.is_empty()
    {
        match imports::collect(pool, &l, &root, w.imports).await {
            Ok(retry) => again |= retry,
            Err(_) => tracing::warn!("subtitle import deferred until next scan"),
        }
    }
    reconcile(pool, &l, &cfg, missing, again).await?;
    Ok(count)
}
