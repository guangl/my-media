use crate::db::{Result, invalid, offline};
use crate::media::{
    captions,
    files::{current, walk},
    language,
    probe::{self, below},
};
use crate::mymedia::v1::ScanRulesRequest;
use crate::{db, library, resources, services};
use diesel::sql_types::{Array, BigInt, Bool, Double, Text};
use diesel::{QueryableByName, sql_query};
use diesel_async::{AsyncConnection, RunQueryDsl};
use futures_util::{StreamExt, stream};
use identify::identify;
pub use monitor::monitor;
use reconciliation::{check_missing, flush, reconcile, relocations};
pub use rules::rules;
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;
pub(crate) use timing::retire_timing_import;
use tokio::sync::watch;

mod contents;
mod identify;
mod imports;
mod monitor;
mod reconciliation;
mod rules;
mod timing;

#[cfg(test)]
mod tests;

#[derive(QueryableByName)]
struct Config {
    #[diesel(sql_type=Text)]
    kind: String,
    #[diesel(sql_type=Text)]
    language: String,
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
    sql_query("SELECT kind,language,provider,rules::text,rules_version,roots FROM mymedia.library WHERE id=$1::uuid AND NOT retired")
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
    #[diesel(sql_type=Text)]
    embedded: String,
    #[diesel(sql_type=Double)]
    duration: f64,
}

// Manual reclassification and changes to the duration threshold trigger
// probing, but neither should opt older library entries into automatic work.
fn arrival(existing: Option<&Known>, renamed: bool, version: &str) -> bool {
    !renamed
        && existing.is_none_or(|old| {
            old.fingerprint
                .rsplit_once(':')
                .is_some_and(|(source, policy)| policy != "kind" && source != version)
        })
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
    let mut w = walk(&root, &cfg.kind, &cfg.language, &r, tx.clone()).await?;
    let chinese = language::chinese(&cfg.language);
    let mut known=sql_query("SELECT id::text,coalesce(files.file_id,'') AS file_id,path,fingerprint,missing_since IS NOT NULL AS missing,(problem=$3 OR media_info IS NULL OR
          (problem='' AND media_info ? 'video' AND NOT media_info ? 'fileBytes') OR
          (problem='缺少音频轨' AND lower(path) LIKE '%.m2v') OR
          (problem='' AND media_info->'tracks' @? '$[*] ? (@.kind == \"audio\" && !exists(@.profile) && (@.codec == \"eac3\" || @.codec == \"truehd\" || @.title like_regex \"atmos\" flag \"i\"))') IS TRUE) AS retry_probe,
          CASE WHEN $4 AND media_info->>'chinese'='yes' AND NOT media_info ? 'tracks' THEN 'yes'
               ELSE coalesce(jsonb_path_query_array(media_info->'tracks','$[*] ? (@.kind == \"subtitle\")')::text,'[]')
          END AS embedded,coalesce((media_info->>'duration')::float8,0) AS duration FROM mymedia.catalog
          LEFT JOIN (SELECT e.media_id,f.id::text AS file_id FROM mymedia.edition e JOIN mymedia.media_file f ON f.edition_id=e.id) files ON files.media_id=catalog.id
          WHERE library_id=$1::uuid AND root=$2 AND (NOT removed OR EXISTS(SELECT FROM mymedia.hidden_work h WHERE h.identity=mymedia.work_key(catalog.library_id,series,year,id)))")
        .bind::<Text,_>(&l.library).bind::<Text,_>(&root).bind::<Text,_>(probe::TRANSIENT).bind::<Bool,_>(chinese).load::<Known>(&mut db::connection(pool).await?).await.map_err(offline)?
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
        let locale = cfg.language.clone();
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
                    captions::merge_managed(&mut status, &path, &dir, &locale);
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
        if let Some(k) = known.get(&f.path)
            && !k.missing
            && !k.retry_probe
            && k.fingerprint == format!("{}:{}", f.version, r.min_seconds)
        {
            let present = match k.embedded.as_str() {
                "yes" => true, // Legacy Chinese summary without per-track data.
                "[]" => false,
                tracks => captions::embedded(
                    &serde_json::from_str(tracks).map_err(offline)?,
                    &cfg.language,
                ),
            };
            imports::confirm(
                &mut w.captions,
                &f.path,
                present,
                k.duration,
                &cfg.language,
                false,
            )
            .await?;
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
    let mut retry = None;
    let timing_enabled = cfg.provider != "av"
        && std::env::var("MYMEDIA_AUTO_CAPTION_REVIEW").as_deref() == Ok("1")
        && library::auto_import_for(&root);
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
            retry = Some(5);
            continue;
        };
        // New files and probe backfills must publish the track inventory in
        // the same write. Only standalone sidecar changes need another revision.
        let mut timing_source = None;
        if !library::local_only(&cfg.kind) {
            let present = captions::embedded(&media_info["tracks"], &cfg.language);
            let newly_arrived = timing_enabled
                && problem.is_empty()
                && !moves.contains_key(&f.path)
                && !known.contains_key(&f.path);
            timing_source = imports::confirm(
                &mut w.captions,
                &f.path,
                present,
                seconds,
                &cfg.language,
                newly_arrived,
            )
            .await?;
            let labels = w.captions.get(&f.path);
            if let Some(lang) = labels.and_then(|labels| labels.sidecar) {
                media_info["sidecar"] = json!(lang);
            }
            media_info["subtitleTarget"] = json!(if labels.is_some_and(|l| l.target) {
                cfg.language.as_str()
            } else {
                ""
            });
        }
        if !current(&f) {
            known.remove(&f.path);
            retry = Some(5);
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
        let existing = known.remove(&f.path);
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
        let arrival = arrival(existing.as_ref(), previous.is_some(), &f.version);
        let previous_fp = previous
            .and_then(|p| known.remove(p))
            .map(|k| k.fingerprint);
        let large = contents.len() > 100;
        let numbered = cfg.kind == "movie"
            && cfg.provider == "auto"
            && !f.path.to_ascii_lowercase().contains("[tmdbid=")
            && crate::metadata::harvest::private_code(Path::new(&f.path)).is_some();
        rows.push(json!({"numbered":numbered,"previous":previous,"previous_fp":previous_fp,"arrival":arrival,"timing_source":timing_source,
            "path":f.path,"fp":format!("{}:{}",f.version,r.min_seconds),"title":title,"season":season,
            "episode":episode,"year":year,"problem":problem,"info":info,"contents":contents,"media_info":media_info}));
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
        let inventory = serde_json::to_string(&w.captions).map_err(offline)?;
        db::connection(pool)
            .await?
            .transaction::<_, diesel::result::Error, _>(async |conn| {
                let changes = sql_query(include_str!("sidecars.sql"))
                    .bind::<Text, _>(&l.id)
                    .bind::<Text, _>(&l.token)
                    .bind::<Text, _>(&l.library)
                    .bind::<Text, _>(&root)
                    .bind::<Text, _>(&inventory)
                    .bind::<BigInt, _>(cfg.rules_version)
                    .get_result::<db::TextRow>(conn)
                    .await?;
                if changes.data != "[]" {
                    reconciliation::queue_subtitles(conn, &l, &root, &changes.data, true).await?;
                }
                Ok(())
            })
            .await
            .map_err(offline)?;
    }
    if library::auto_import_for(&root) && !library::local_only(&cfg.kind) {
        let obsolete = w
            .captions
            .into_iter()
            .filter_map(|(video, labels)| {
                (!labels.obsolete.is_empty() || labels.check_timing_copy)
                    .then_some((video, labels.obsolete))
            })
            .collect();
        match imports::collect(pool, &l, &root, w.imports, obsolete).await {
            Ok(delay) => retry = retry.into_iter().chain(delay).min(),
            Err(_) => tracing::warn!("subtitle import deferred until next scan"),
        }
    }
    reconcile(pool, &l, &cfg, missing, retry).await?;
    Ok(count)
}
