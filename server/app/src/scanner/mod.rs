use crate::db::{Result, invalid, offline};
use crate::media::{
    captions,
    files::{current, walk},
    probe::{self, below},
};
use crate::mymedia::v1::ScanRulesRequest;
use crate::{db, library, resources, services};
use diesel::sql_types::{Array, BigInt, Bool, Text};
use diesel::{QueryableByName, sql_query};
use diesel_async::RunQueryDsl;
use futures_util::{StreamExt, stream};
use identify::identify;
pub use monitor::monitor;
use reconciliation::{check_missing, flush, reconcile, relocations};
pub use rules::rules;
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;
use tokio::sync::watch;

mod contents;
mod identify;
mod imports;
mod monitor;
mod reconciliation;
mod rules;

#[cfg(test)]
mod tests;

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

pub struct Lease {
    pub id: String,
    pub token: String,
    pub library: String,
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
            let _guard = if resources::playback_active() {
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
    if crate::library::auto_import() && !library::local_only(&cfg.kind) && !w.imports.is_empty() {
        match imports::collect(pool, &l, &root, w.imports).await {
            Ok(retry) => again |= retry,
            Err(_) => tracing::warn!("subtitle import deferred until next scan"),
        }
    }
    reconcile(pool, &l, &cfg, missing, again).await?;
    Ok(count)
}
