use crate::db::{Result, invalid, offline};
use crate::mymedia::v1::{FieldValue, ScanRulesRequest, ScanRulesResponse};
use crate::{db, library, metadata, metrics, playback, services};
use diesel::sql_types::{Array, BigInt, Bool, Text};
use diesel::{QueryableByName, sql_query};
use diesel_async::RunQueryDsl;
use files::{Rules, current, walk};
pub use files::{same, version};
use identify::identify;
pub use monitor::monitor;
use probe::{below, probe};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;
use tokio::sync::watch;

mod files;
mod identify;
mod monitor;
mod probe;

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
    sql_query("SELECT kind,provider,rules::text,rules_version,roots FROM mymedia.library WHERE id=$1::uuid")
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
    id: String,
    #[diesel(sql_type=Text)]
    path: String,
    #[diesel(sql_type=Text)]
    fingerprint: String,
    #[diesel(sql_type=Bool)]
    missing: bool,
    #[diesel(sql_type=Bool)]
    held: bool,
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
            Rules::parse(&r)?;
            metadata::provider(&r.provider)?;
            r.action.clear();
            r.after.clear();
            let mut c = db::connection(pool).await?;
            sql_query("WITH updated AS (UPDATE mymedia.library SET provider=$2,rules=$3::jsonb,rules_version=rules_version+1,dirty_at=now() WHERE id=$1::uuid RETURNING id)
            UPDATE mymedia.catalog SET provider=CASE WHEN external_id='' THEN $2 ELSE provider END,
            refresh_at=CASE WHEN problem='' THEN now() END,claim=NULL,revision=revision+1
            WHERE library_id IN (SELECT id FROM updated) AND NOT removed AND ((external_id='' AND provider<>$2) OR $4)")
                .bind::<Text,_>(&r.library_id).bind::<Text,_>(&r.provider).bind::<Text,_>(serde_json::to_string(&r).map_err(offline)?)
                .bind::<Bool,_>(settings(&cfg,&r.library_id)?.refresh_days!=r.refresh_days).execute(&mut c).await.map_err(offline)?;
        }
        "preview" => {
            let downloading = services::downloads(pool).await?;
            let mut rows = Vec::new();
            for root in cfg.roots {
                let (tx, _rx) = watch::channel(0);
                let w = walk(&root, &r, tx).await?;
                reply.excluded += w.skip.len() as u32;
                rows.extend(w.skip);
                for f in w.files {
                    let reason = if downloading
                        .iter()
                        .any(|p| Path::new(&f.path).starts_with(p))
                    {
                        reply.excluded += 1;
                        "下载中"
                    } else if r.min_seconds > 0 && below(probe(&f).await.2, r.min_seconds) {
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
    let n=sql_query("WITH valid AS (
        SELECT s.id,l.provider FROM mymedia.scan s JOIN mymedia.library l ON l.id=s.library_id
        WHERE s.id=$1::uuid AND s.lease=$2::uuid AND s.status='running' AND s.expires>now()
        AND l.rules_version=$6 AND s.library_id=$3::uuid FOR UPDATE OF s FOR SHARE OF l
    )
    INSERT INTO mymedia.catalog AS c(library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider,refresh_at)
    SELECT $3::uuid,$4,x.path,x.fp,x.title,x.season,x.episode,x.year,x.info,x.problem,v.provider,
        CASE WHEN x.problem='' THEN now() END
    FROM valid v CROSS JOIN jsonb_to_recordset($5::jsonb) AS x(path text,fp text,title text,season text,episode text,year text,info text,problem text)
    ON CONFLICT(library_id,path) DO UPDATE SET fingerprint=excluded.fingerprint,technical=excluded.technical,
        root=excluded.root,problem=excluded.problem,claim=NULL,refresh_at=excluded.refresh_at,
        removed=false,missing_since=NULL,held=false,note='',thumbnail='',revision=c.revision+1")
        .bind::<Text,_>(&l.id).bind::<Text,_>(&l.token).bind::<Text,_>(&l.library).bind::<Text,_>(root)
        .bind::<Text,_>(serde_json::to_string(rows).map_err(offline)?).bind::<BigInt,_>(rules_version)
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    if n != rows.len() {
        return Err(invalid("扫描租约或规则已变化"));
    }
    metrics::INGESTED.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
    rows.clear();
    Ok(())
}

async fn reconcile(
    pool: &db::Db,
    l: &Lease,
    cfg: &Config,
    missing: Vec<String>,
    held: bool,
    again: bool,
) -> Result<()> {
    let mass = held || missing.len() >= 5;
    sql_query("WITH valid AS (
        SELECT s.library_id FROM mymedia.scan s JOIN mymedia.library l ON l.id=s.library_id
        WHERE s.id=$1::uuid AND s.lease=$2::uuid AND s.status='running' AND s.expires>now() AND l.rules_version=$3 FOR UPDATE OF s
    ), gone AS (
        UPDATE mymedia.catalog c SET missing_since=COALESCE(missing_since,now()),held=$5,
          removed=NOT $5 AND missing_since IS NOT NULL AND missing_since<now()-interval '30 seconds',claim=NULL,revision=revision+1
        WHERE library_id IN (SELECT library_id FROM valid) AND id::text=ANY($4) AND NOT removed
          AND (missing_since IS NULL OR held<>$5 OR (NOT held AND missing_since<now()-interval '30 seconds'))
        RETURNING removed
    )
    UPDATE mymedia.library SET dirty_at=LEAST(dirty_at,now()+CASE WHEN $6 THEN interval '5 seconds' ELSE interval '35 seconds' END)
    WHERE id IN(SELECT library_id FROM valid) AND ($6 OR (NOT $5 AND EXISTS(SELECT FROM gone WHERE NOT removed)))")
        .bind::<Text,_>(&l.id).bind::<Text,_>(&l.token).bind::<BigInt,_>(cfg.rules_version)
        .bind::<Array<Text>,_>(missing).bind::<Bool,_>(mass).bind::<Bool,_>(again)
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    Ok(())
}

pub async fn scan(pool: &db::Db, l: Lease, root: String, tx: watch::Sender<i32>) -> Result<i32> {
    let cfg = config(pool, &l.library).await?;
    let r = settings(&cfg, &l.library)?;
    let w = walk(&root, &r, tx.clone()).await?;
    let mut known=sql_query("SELECT id::text,path,fingerprint,missing_since IS NOT NULL AS missing,held FROM mymedia.catalog WHERE library_id=$1::uuid AND root=$2 AND NOT removed")
        .bind::<Text,_>(&l.library).bind::<Text,_>(&root).load::<Known>(&mut db::connection(pool).await?).await.map_err(offline)?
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
            !k.missing && k.fingerprint == format!("{}:{}", f.version, r.min_seconds)
        }) {
            known.remove(&f.path);
            count += 1;
        } else {
            changed.push(f)
        }
    }
    tx.send_replace(count);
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
    for f in changed {
        if playback::active() {
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        if downloading
            .iter()
            .any(|p| Path::new(&f.path).starts_with(p))
        {
            known.remove(&f.path);
            again = true;
            continue;
        }
        if !current(&f) {
            known.remove(&f.path);
            again = true;
            continue;
        }
        let (problem, info, seconds) = probe(&f).await;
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
        let (title, season, episode, year) =
            identify(Path::new(&f.path), Path::new(&root), &cfg.kind);
        rows.push(json!({"path":f.path,"fp":format!("{}:{}",f.version,r.min_seconds),"title":title,"season":season,"episode":episode,"year":year,"problem":problem,"info":info}));
        count += 1;
        tx.send_replace(count);
        if rows.len() >= 64 || count == 1 {
            flush(pool, &l, &root, cfg.rules_version, &mut rows).await?
        }
    }
    flush(pool, &l, &root, cfg.rules_version, &mut rows).await?;
    if library::check_root(&root).is_none() {
        return Err(invalid("目录已离线"));
    }
    let mut missing = vec![];
    let mut hold = false;
    for (path, k) in known {
        if k.held {
            hold = true
        }
        if Path::new(&path).try_exists().map_err(offline)? {
            // Existing files filtered by a changed rule are hidden, never unlinked.
            if !k.missing {
                hold = true
            }
        }
        missing.push(k.id);
    }
    hold |= !missing.is_empty() && missing.len() * 2 >= total;
    reconcile(pool, &l, &cfg, missing, hold, again).await?;
    Ok(count)
}
