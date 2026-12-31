use crate::infrastructure::db::{Result, invalid, offline};
use crate::media::{
    captions,
    files::{current, walk},
    probe::{self, below},
};
use crate::mymedia::v1::ScanRulesRequest;
use crate::{infrastructure::db, infrastructure::resources, infrastructure::services, library};
use diesel::sql_types::{BigInt, Text};
use diesel::{QueryableByName, sql_query};
use diesel_async::{AsyncConnection, RunQueryDsl};
use futures_util::{StreamExt, stream};
use media_organizer_core::identify::identify;
use media_probe_core::report;
pub use monitor::monitor;
use reconciliation::{check_missing, flush, reconcile, relocations};
pub use rules::rules;
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;
pub(crate) use timing::retire_timing_import;
use tokio::sync::watch;

pub(crate) mod contents;
mod imports;
mod monitor;
mod reconciliation;
mod rules;
mod timing;

#[cfg(test)]
#[path = "../../../../tests/app/ingestion/scanner/tests.rs"]
mod tests;

#[derive(serde::Deserialize)]
struct Config {
    kind: String,
    language: String,
    provider: String,
    rules_version: i64,
    roots: Vec<String>,
    #[serde(flatten)]
    rules: serde_json::Value,
}

async fn config(pool: &db::Db, id: &str) -> Result<Config> {
    let mut row=sql_query(r#"SELECT kind,language,provider,rules_version,roots,
        rule_folders AS folders,rule_extensions_list AS extensions,rule_globs AS globs,rule_patterns AS patterns,
        rule_min_kib AS "minKib",rule_min_seconds AS "minSeconds",refresh_days AS "refreshDays",coalesce(watch,true) AS watch
        FROM mymedia.library WHERE id=$1::uuid AND NOT retired"#)
        .bind::<Text,_>(id).get_result::<db::ValueRow>(&mut *db::connection(pool).await?).await.map_err(|_|invalid("媒体库不存在"))?;
    row.data
        .as_object_mut()
        .unwrap()
        .retain(|_, v| !v.is_null());
    serde_json::from_value(row.data).map_err(offline)
}

fn settings(cfg: &Config, id: &str) -> Result<ScanRulesRequest> {
    let mut r: ScanRulesRequest = serde_json::from_value(cfg.rules.clone()).map_err(offline)?;
    r.provider = cfg.provider.clone();
    r.library_id = id.into();
    Ok(r)
}

#[derive(serde::Deserialize)]
struct Stored {
    file_id: String,
    id: String,
    path: String,
    fingerprint: String,
    missing: bool,
    duration: f64,
    problem: String,
    probe_present: bool,
    video: bool,
    sized: bool,
    has_tracks: bool,
    probe_chinese: Option<String>,
}

struct Known {
    file_id: String,
    id: String,
    path: String,
    fingerprint: String,
    missing: bool,
    retry_probe: bool,
    embedded: bool,
    duration: f64,
}

impl Stored {
    fn known(self, locale: &str) -> Known {
        let retry_probe = report::incomplete_probe(
            &self.path,
            &self.problem,
            self.probe_present,
            self.video,
            self.sized,
        );
        let embedded = subtitle_core::captions::legacy_embedded(
            locale,
            self.probe_chinese.as_deref() == Some("yes"),
            self.has_tracks,
        );
        Known {
            retry_probe,
            embedded,
            file_id: self.file_id,
            id: self.id,
            path: self.path,
            fingerprint: self.fingerprint,
            missing: self.missing,
            duration: self.duration,
        }
    }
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

fn delivered(path: &Path, root: &Path, version: &str) -> bool {
    let Some(relative) = path.strip_prefix(root).ok().and_then(Path::to_str) else {
        return false;
    };
    let mut data = [0; 1024];
    rustix::fs::lgetxattr(path, subscription_core::ORGANIZED_PATH, &mut data[..])
        .is_ok_and(|len| subscription_core::delivered(relative, version, &data[..len]))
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
    let mut known=db::connection(pool).await?.build_transaction().read_only().repeatable_read()
        .run::<_,diesel::result::Error,_>(async |c| {
        let mut known=sql_query("SELECT id::text,coalesce(files.file_id,'') AS file_id,path,fingerprint,missing_since IS NOT NULL AS missing,
          problem,probe_present,probe_video IS NOT NULL AS video,probe_file_bytes IS NOT NULL AS sized,
          has_tracks,probe_chinese,coalesce(probe_duration,0) AS duration FROM mymedia.catalog_item
          LEFT JOIN (SELECT e.media_id,f.id::text AS file_id FROM mymedia.edition e JOIN mymedia.media_file f ON f.edition_id=e.id) files ON files.media_id=catalog_item.id
          WHERE library_id=$1::uuid AND root=$2 AND (NOT removed OR EXISTS(SELECT FROM mymedia.hidden_work h WHERE h.identity=mymedia.work_key(catalog_item.library_id,series,year,id)))")
        .bind::<Text,_>(&l.library).bind::<Text,_>(&root).load::<db::ValueRow>(c).await?
        .into_iter().map(|row|{
            let item=serde_json::from_value::<Stored>(row.data)
                .map_err(|e|diesel::result::Error::DeserializationError(Box::new(e)))?.known(&cfg.language);
            Ok((item.path.clone(),item))
        }).collect::<diesel::QueryResult<HashMap<_,_>>>()?;
        let tracks=sql_query("SELECT c.path,t.item_id,t.position,t.kind,t.title,t.language,t.codec
            FROM mymedia.catalog_track t JOIN mymedia.catalog_item c ON c.id=t.item_id
            WHERE c.library_id=$1::uuid AND c.root=$2 AND (t.kind='subtitle'
               OR (t.kind='audio' AND t.profile IS NULL AND NOT t.profile_provided AND c.problem=''))")
            .bind::<Text,_>(&l.library).bind::<Text,_>(&root).load::<db::ValueRow>(c).await?;
        for row in db::catalog::properties_for(c,"track_property",tracks).await?{
            let t=row.data;
            if let Some(item)=t["path"].as_str().and_then(|path|known.get_mut(path)) {
                item.retry_probe |= report::needs_audio_profile(&t);
                item.embedded |= captions::embedded(&serde_json::Value::Array(vec![t]),&cfg.language);
            }
        }
        Ok(known)
    }).await.map_err(offline)?;
    let short = if r.min_seconds > 0 {
        sql_query(
            "SELECT path,fingerprint FROM mymedia.short_file WHERE library_id=$1::uuid AND root=$2",
        )
        .bind::<Text, _>(&l.library)
        .bind::<Text, _>(&root)
        .load::<Short>(&mut *db::connection(pool).await?)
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
            let present = k.embedded;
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
        services::downloads()
            .await
            .map_err(|_| invalid("下载器不可用，暂缓检查新文件"))?
    };
    let mut retry = None;
    let timing_enabled = subtitle_core::intake::timing_enabled(
        &cfg.provider,
        std::env::var("MYMEDIA_AUTO_CAPTION_REVIEW").as_deref() == Ok("1"),
        library::auto_import_for(&root),
    );
    let subscription_root = library::subscription_root(Path::new(&root));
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
            let newly_arrived = subtitle_core::intake::arriving(
                timing_enabled,
                &problem,
                moves.contains_key(&f.path),
                known.contains_key(&f.path),
            );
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
        // A quality swap is a new physical file for the same catalogue entry.
        // The backup survives service restarts and proves which file was replaced.
        let upgrade_from = if let Some(old) = existing
            .as_ref()
            .filter(|old| subscription_core::check_upgrade(arrival, &problem, old.missing))
        {
            let path = f.path.clone();
            let prior = old.fingerprint.clone();
            tokio::task::spawn_blocking(move || {
                reconciliation::quality_backup(Path::new(&path), &prior).then_some(prior)
            })
            .await
            .map_err(offline)?
        } else {
            None
        };
        let organized = (subscription_root && existing.is_none() && previous.is_none())
            .then(|| delivered(Path::new(&f.path), Path::new(&root), &f.version));
        let previous_fp = previous
            .and_then(|p| known.remove(p))
            .map(|k| k.fingerprint);
        let large = contents.len() > 100;
        let source = metadata_providers::refresh::scan::source(&cfg.kind, &cfg.provider, &f.path);
        rows.push(json!({"source":source,"kind":cfg.kind,"previous":previous,"previous_fp":previous_fp,"arrival":arrival && upgrade_from.is_none(),"upgrade_from":upgrade_from,"timing_source":timing_source,
            "organized":organized,"path":f.path,"fp":format!("{}:{}",f.version,r.min_seconds),"title":title,"season":season,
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
        let inventory = w
            .captions
            .iter()
            .map(|(path, labels)| {
                let labels = json!(labels);
                json!([path, labels["sidecar"], labels["target"]])
            })
            .collect::<Vec<_>>();
        (*db::connection(pool).await?)
            .transaction::<_, diesel::result::Error, _>(async |conn| {
                sql_query("CREATE TEMP TABLE scan_sidecars(path text PRIMARY KEY,sidecar text,target boolean) ON COMMIT DROP")
                    .execute(conn).await?;
                db::insert(conn,"INSERT INTO scan_sidecars(path,sidecar,target)",
                    &["text","text","boolean"],&inventory).await?;
                let changes = sql_query(include_str!("sidecars.sql"))
                    .bind::<Text, _>(&l.id)
                    .bind::<Text, _>(&l.token)
                    .bind::<Text, _>(&l.library)
                    .bind::<Text, _>(&root)
                    .bind::<BigInt, _>(cfg.rules_version)
                    .load::<db::TextRow>(conn)
                    .await?;
                if !changes.is_empty() {
                    let rows: Vec<_> = changes
                        .into_iter()
                        .map(|row| json!({"path":row.data}))
                        .collect();
                    reconciliation::queue_subtitles(
                        conn,
                        &l,
                        &root,
                        &rows,
                        true,
                    )
                    .await?;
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
