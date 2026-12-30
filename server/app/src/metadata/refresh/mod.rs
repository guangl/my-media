use super::string;
use crate::{
    infrastructure::{
        db::{self, Database, Result, ValueRow, offline},
        resources,
    },
    library::{
        self, actresses, poster,
        prefetch::{Work, cache},
    },
    media,
};
use chrono::Utc;
use diesel::sql_types::{BigInt, Bool, Integer, Nullable, Text};
use diesel::{OptionalExtension, sql_query};
use diesel_async::{AsyncConnection, RunQueryDsl};
use host::Library;
use metadata_providers::av::credits::CreditNames;
use metadata_providers::refresh::{
    self, Preparation, preparation_key,
    workflow::{Outcome, run, schedule},
};
use serde_json::Value;
use std::{ops::Deref, sync::Arc, time::Duration};
use tokio::sync::{Mutex, watch};

mod host;
mod related;
mod review;
mod thumbnail;
mod translation;

#[derive(serde::Deserialize)]
struct Job {
    id: String,
    claim: String,
    #[serde(flatten)]
    input: refresh::Job,
    library_provider: String,
    previously_automatic: bool,
    revision: i64,
    fingerprint: String,
    #[serde(default)]
    needs_video_details: bool,
    thumbnail: String,
}

impl Deref for Job {
    type Target = refresh::Job;
    fn deref(&self) -> &Self::Target {
        &self.input
    }
}
async fn stale(pool: &db::Db, job: &Job) -> Result<()> {
    // Losing the mount during collection does not imply a changed file.
    // Keep the original due time and retry budget until the root returns.
    if library::check_root(&job.root).is_none() {
        sql_query(
            "WITH released AS (
            UPDATE mymedia.catalog_item SET claim=NULL,claimed_until=NULL
            WHERE id=$1::uuid AND claim=$2::uuid AND revision=$3
            RETURNING library_id,root
        ) UPDATE mymedia.library l SET unavailable=array_append(l.unavailable,r.root)
          FROM released r WHERE l.id=r.library_id AND NOT l.retired
          AND r.root=ANY(l.roots) AND NOT r.root=ANY(l.unavailable)",
        )
        .bind::<Text, _>(&job.id)
        .bind::<Text, _>(&job.claim)
        .bind::<BigInt, _>(job.revision)
        .execute(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
        return Ok(());
    }
    sql_query("WITH stale AS (
        UPDATE mymedia.catalog_item SET claim=NULL,claimed_until=NULL,fingerprint=fingerprint||':stale',problem='等待重新检查文件',refresh_at=NULL,revision=revision+1
        WHERE id=$1::uuid AND claim=$2::uuid AND revision=$3 RETURNING library_id
    ) UPDATE mymedia.library SET dirty_at=now() WHERE id IN (SELECT library_id FROM stale)")
        .bind::<Text,_>(&job.id).bind::<Text,_>(&job.claim).bind::<BigInt,_>(job.revision)
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    Ok(())
}

async fn refresh(pool: &db::Db, gate: &Mutex<()>) -> Result<bool> {
    // Local artwork and probes need no peer. Leave other jobs queued without
    // spending retry attempts while the metadata endpoint is unavailable.
    let remote = super::endpoint().is_ok();
    let guard = gate.lock().await;
    let row=db::connection(pool).await?.transaction::<_,diesel::result::Error,_>(async |conn|{
    let mut rows=sql_query(db::projection::render("WITH gate AS MATERIALIZED (SELECT mymedia.in_window('metadata') AND mymedia.work_claim('metadata',$1) locked), due AS (
      SELECT c.id FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id,gate
      WHERE gate.locked AND ($2 OR c.provider='local' OR
         (c.provider='auto' AND c.external_id='' AND c.note=''
          AND NOT c.force_refresh AND c.refresh_failures=0))
      AND NOT removed AND missing_since IS NULL AND problem='' AND NOT (root=ANY(l.unavailable))
      AND c.note<>@{pending_intake} AND refresh_at<=now() AND (claim IS NULL OR claimed_until<now())
      ORDER BY refresh_priority DESC,refresh_at,c.id LIMIT 1 FOR UPDATE OF c SKIP LOCKED), claimed AS (
      UPDATE mymedia.catalog_item c SET claim=gen_random_uuid(),claimed_until=now()+interval '2 minutes'
      FROM due,mymedia.library l WHERE c.id=due.id AND l.id=c.library_id
      RETURNING c.id, c.claim, c.library_id, c.revision, c.path, c.root, c.fingerprint, c.series, c.year,
         c.season, c.episode, c.locked, c.provider, c.external_id,
         c.force_refresh, c.thumbnail, c.probe_file_bytes IS NULL AS needs_video_details,
         l.provider AS library_provider,
         floor(greatest(0,extract(epoch from (now()-c.refresh_at))*1000))::bigint AS queued_ms, l.kind,
         coalesce(c.meta_automatic,false) AS previously_automatic,
         l.language, COALESCE(l.refresh_days,0) AS days)
      SELECT claimed.*,a.item_id AS identified,coalesce(e.bangumi,0) AS bangumi,
             coalesce(a.bangumi_episode,0) AS bangumi_episode,a.air,a.verified_kind,a.verified_tmdb_id,a.verified_season,a.verified_episode,
             t.kind AS target_kind,t.tmdb_id,t.season AS target_season,t.episode AS target_episode
      FROM claimed LEFT JOIN mymedia.anime_identification a ON a.item_id=claimed.id AND a.fingerprint=claimed.fingerprint
      LEFT JOIN mymedia.anime_episode e ON e.bangumi_episode=a.bangumi_episode
      LEFT JOIN mymedia.episode_target t ON t.bangumi_episode=e.bangumi_episode ORDER BY t.position"))
      .bind::<Bool,_>(resources::playback_active()).bind::<Bool,_>(remote).load::<ValueRow>(conn).await?;
      if let Some(first)=rows.first_mut(){
          db::catalog::load(conn,std::slice::from_mut(first)).await?;
          let id=first.data["id"].as_str().unwrap();
          first.data["guard"]=refresh_snapshot(conn,id).await?;
      }
      Ok(rows)
    }).await.map_err(offline)?;
    drop(guard);
    let Some(first) = row.first() else {
        return Ok(false);
    };
    let mut claimed = first.data.clone();
    if !claimed["verified_tmdb_id"].is_null() {
        claimed["verified"] = serde_json::json!({"type":claimed["verified_kind"],"id":claimed["verified_tmdb_id"],
            "season":claimed["verified_season"],"episode":claimed["verified_episode"]});
    }
    claimed["targets"]=row.into_iter().filter(|r|!r.data["tmdb_id"].is_null()).map(|r|{
        let v=r.data;
        serde_json::json!({"type":v["target_kind"],"id":v["tmdb_id"],"season":v["target_season"],"episode":v["target_episode"]})
    }).collect();
    let guard = claimed["guard"].take();
    let original = claimed["fields"].clone();
    refresh::scan::identification(&mut claimed);
    let mut j: Job = serde_json::from_value(claimed).map_err(offline)?;
    j.input
        .configure(&j.library_provider, j.previously_automatic);
    let fresh =
        |j: &Job| media::same(&j.path, &j.fingerprint) && library::check_root(&j.root).is_some();
    if !fresh(&j) {
        stale(pool, &j).await?;
        return Ok(true);
    }
    let details = if j.needs_probe(j.needs_video_details) {
        media::probe::missing_video_details(&j.path, &j.fingerprint).await
    } else {
        None
    };
    let host = Library {
        pool,
        claim: &j.claim,
    };
    let artwork = thumbnail::Artwork {
        id: &j.id,
        claim: &j.claim,
    };
    // A new or replaced automatic item can collect local artwork on its first pass.
    // Keep its automatic binding and the usual daily unmatched retry.
    let local_pass = !remote && j.provider == "auto";
    if local_pass {
        j.input.provider = "local".into();
    }
    let Outcome {
        id,
        note,
        days,
        thumbnail,
        identification,
        public_artwork,
        translation_permit,
    } = run(&host, &artwork, &mut j.input, &j.thumbnail).await;
    let (note, days) = if local_pass {
        j.input.provider = "auto".into();
        ("等待元数据服务".to_owned(), 1)
    } else {
        (note, days)
    };
    if public_artwork {
        super::artwork::persist(&j.fields).await;
    }
    let sources = j
        .input
        .fields
        .as_object_mut()
        .and_then(|fields| fields.remove("_actressSources"))
        .unwrap_or_default();
    let n = if fresh(&j) {
        // A subtitle worker may publish new media_info while we fetch metadata.
        // On a revision change, compare every other catalogue column with the
        // claimed snapshot. Probe-only changes are intentionally excluded.
        let target = &identification["target"];
        let number = |v: &Value| {
            v.as_i64()
                .map(|n| n as i32)
                .or_else(|| v.as_str()?.parse().ok())
        };
        db::connection(pool).await?.transaction::<_,diesel::result::Error,_>(async |conn|{
        let limits=sql_query("SELECT c.refresh_failures,w.retries,w.delay,c.force_refresh,c.revision,c.note
            FROM mymedia.catalog_item c CROSS JOIN mymedia.work_limit w
            WHERE c.id=$1::uuid AND c.claim=$2::uuid AND w.kind='metadata' FOR UPDATE OF c")
            .bind::<Text,_>(&j.id).bind::<Text,_>(&j.claim)
            .get_result::<db::TupleRow>(conn).await.optional()?;
        let Some(limits)=limits else{return Ok(0)};
        let (failures,retries,delay,forced,revision,previous):(i32,i32,i32,bool,i64,String)=serde_json::from_value(limits.data)
            .map_err(|e|diesel::result::Error::DeserializationError(Box::new(e)))?;
        if revision!=j.revision{
            if revision<j.revision || refresh_snapshot(conn,&j.id).await?!=guard{return Ok(0);}
            let mut current=ValueRow{data:serde_json::json!({"id":j.id})};
            db::catalog::load(conn,std::slice::from_mut(&mut current)).await?;
            if current.data["fields"]!=original{return Ok(0);}
        }
        let next=schedule(note,days,failures,retries,delay,forced);
        let n=sql_query("WITH saved AS (UPDATE mymedia.catalog_item AS c SET provider=$8,external_id=$4,thumbnail=$6,
        series=coalesce($15,series),
        note=$5,claim=NULL,claimed_until=NULL,revision=revision+1,force_refresh=$17,
        refreshed_at=now(),refresh_failures=$18,
        refresh_at=now()+make_interval(days=>$7,secs=>$16)
        WHERE id=$1::uuid AND claim=$2::uuid AND claimed_until>now() AND NOT removed
          AND revision=$3
        RETURNING id,fingerprint),
        linked AS (INSERT INTO mymedia.anime_identification AS a(item_id,fingerprint,bangumi_episode,air,
            verified_kind,verified_tmdb_id,verified_season,verified_episode)
        SELECT id,fingerprint,nullif($9::int,0),$10::date,$11,$12::int,$13::int,$14::int FROM saved WHERE $9::int IS NOT NULL
        ON CONFLICT(item_id) DO UPDATE SET fingerprint=excluded.fingerprint,bangumi_episode=excluded.bangumi_episode,air=excluded.air,
            verified_kind=excluded.verified_kind,verified_tmdb_id=excluded.verified_tmdb_id,verified_season=excluded.verified_season,
            verified_episode=excluded.verified_episode WHERE a.fingerprint<>excluded.fingerprint)
        SELECT id FROM saved")
        .bind::<Text,_>(&j.id).bind::<Text,_>(&j.claim).bind::<BigInt,_>(revision).bind::<Text,_>(&id)
        .bind::<Text,_>(&next.note).bind::<Text,_>(&thumbnail).bind::<Nullable<Integer>,_>(next.days).bind::<Text,_>(&j.provider).bind::<Nullable<Integer>,_>(number(&identification["bid"]))
        .bind::<Nullable<Text>,_>(identification["air"].as_str()).bind::<Nullable<Text>,_>(target["type"].as_str())
        .bind::<Nullable<Integer>,_>(number(&target["id"])).bind::<Nullable<Integer>,_>(number(&target["season"])).bind::<Nullable<Integer>,_>(number(&target["episode"]))
        .bind::<Nullable<Text>,_>(refresh::scan::canonical_series(&j.input,&id))
        .bind::<Integer,_>(next.seconds).bind::<Bool,_>(next.forced).bind::<Integer,_>(next.failures)
        .execute(conn).await?;
        if n>0 && let Some((category,message))=next.notice(&previous,failures){
            db::item_notice(conn,&j.id,category,&message).await?;
        }
        if n>0 && let Some(info)=&details {db::probe::fill_missing(conn,&j.id,info).await?;}
        if n>0 && j.input.provider==CreditNames::PROVIDER {
            actresses::link(conn,&j.input.library_id,&j.id,&mut j.input.fields,&sources,&j.input.locked,&j.input.language).await?;
        }
        if n>0 && original!=j.fields {db::catalog::store(conn,&[(serde_json::json!(j.id),j.fields.clone())]).await?;}
        Ok(n)
        }).await.map_err(offline)?
    } else {
        stale(pool, &j).await?;
        0
    };
    drop(translation_permit);
    if n > 0 {
        crate::library::storage::changed();
    }
    if n == 0
        && thumbnail != j.thumbnail
        && let Some(name) = thumbnail.strip_prefix("/images/catalog/")
        && name.ends_with(".webp")
        && !name.contains('/')
    {
        let _ = tokio::fs::remove_file(db::data().join("shared/images/catalog").join(name)).await;
    }
    Ok(true)
}

pub async fn worker(database: Arc<Database>, shutdown: watch::Receiver<()>) {
    let mut workers = tokio::task::JoinSet::new();
    if crate::infrastructure::services::metadata_configured() {
        workers.spawn(review::worker(database.clone(), shutdown.clone()));
    }
    // Both queues use the same nonblocking PostgreSQL advisory lock. Avoid
    // treating contention between our own workers as an empty queue.
    let claim_gate = Arc::new(Mutex::new(()));
    for lane in 0..4 {
        let gate = claim_gate.clone();
        let database = database.clone();
        let mut stop = shutdown.clone();
        workers.spawn(async move {
            let mut delay = lane * 300;
            let mut manual_first = lane % 2 == 0;
            loop {
                tokio::select! {
                    biased;
                    _ = stop.changed() => break,
                    _ = tokio::time::sleep(Duration::from_millis(delay)) => {}
                }
                delay = if let Ok(pool) = database.ready().await
                    && stop.has_changed().is_ok()
                    && {
                        manual_first = !manual_first;
                        let mut claimed = false;
                        for manual in [manual_first, !manual_first] {
                            let result = if manual {
                                super::harvest::step(pool, &gate).await
                            } else {
                                refresh(pool, &gate).await
                            };
                            if matches!(result, Ok(true)) {
                                claimed = true;
                                break;
                            }
                            if result.is_err() {
                                tracing::warn!(manual, "元数据任务领取或提交失败");
                            }
                        }
                        claimed
                    } {
                    if resources::playback_active() {
                        2000
                    } else {
                        10
                    }
                } else {
                    1500
                };
            }
        });
    }
    while workers.join_next().await.is_some() {}
}

#[cfg(test)]
#[path = "../../../../tests/app/metadata/refresh/tests.rs"]
mod tests;

async fn prepared(lib: &str, lang: &str, provider: &str, id: &str) -> Option<Value> {
    let raw = cache::read(&preparation_key(lib, lang, provider, id), 2 * 1024 * 1024).await?;
    let fields: Value = serde_json::from_slice(&raw).ok()?;
    fields.is_object().then_some(fields)
}
pub(crate) async fn prepare(pool: &db::Db, w: &Work, translate: bool) -> Option<Value> {
    let input = Preparation {
        library: &w.library,
        language: &w.language,
        provider: &w.provider,
        id: &w.id,
        kind: &w.kind,
        automatic: w.automatic,
        chinese: subtitle_core::language::chinese(&w.language),
    };
    let provider = input.cache_provider();
    let key = preparation_key(&w.library, &w.language, &provider, &w.id);
    let localized = format!("localized:{key}");
    if let Some(bytes) = cache::read(&localized, 2 * 1024 * 1024).await
        && let Ok(mut data) = serde_json::from_slice(&bytes)
    {
        translation::cached_names(pool, w, &mut data).await;
        return Some(data);
    }
    let claim = format!("pre-{}", Utc::now().timestamp_micros());
    let data = if let Some(data) = prepared(&w.library, &w.language, &provider, &w.id).await {
        data
    } else {
        let data = refresh::prepare(
            &Library {
                pool,
                claim: &claim,
            },
            input,
        )
        .await?;
        if !input.cacheable(&data, poster::is_poster(&string(&data["poster"]))) {
            return Some(if translate {
                translation::localize(pool, w, data).await.0
            } else {
                data
            });
        }
        let _ = cache::store(&key, &serde_json::to_vec(&data).ok()?).await;
        data
    };
    if !translate {
        return Some(data);
    }
    let (translated, complete) = translation::localize(pool, w, data).await;
    if complete {
        let _ = cache::store(&localized, &serde_json::to_vec(&translated).ok()?).await;
    }
    Some(translated)
}

// The caller holds the item lock. Metadata lives in catalog::load, while
// probe and receipt changes may safely finish under the same claim.
async fn refresh_snapshot(c: &mut db::Conn, id: &str) -> diesel::QueryResult<Value> {
    sql_query(
        "SELECT library_id,root,path,fingerprint,series,season,episode,year,technical,problem,
        provider,external_id,locked,missing_since,held,removed,refresh_at,claim,claimed_until,
        force_refresh,note,thumbnail,added_at,changed_at,manual_cut,refresh_failures,refreshed_at,
        refresh_priority,refresh_hold FROM mymedia.catalog_item WHERE id=$1::uuid",
    )
    .bind::<Text, _>(id)
    .get_result::<ValueRow>(c)
    .await
    .map(|row| row.data)
}
