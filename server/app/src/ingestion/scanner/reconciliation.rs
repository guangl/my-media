use crate::infrastructure::db::{Result, invalid, offline};
use crate::media::files::{self, checked_exists};
use crate::{infrastructure::db, infrastructure::telemetry, library};
use diesel::sql_types::{Array, BigInt, Integer, Nullable, Text};
use diesel::{QueryableByName, sql_query};
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};

use super::{Config, Known, Lease};
use media_organizer_core::naming::Arrival;
use metadata_providers::refresh::scan;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use uuid::Uuid;

#[derive(QueryableByName)]
struct QueueControl {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Nullable<Text>)]
    refresh_hold: Option<String>,
    #[diesel(sql_type = Integer)]
    refresh_failures: i32,
}

// Rename changes ctime. Match only a unique (device, inode, size, mtime)
// pair within this root. Never merge copies or infer identity from a title.
fn physical_key(fp: &str) -> Option<&str> {
    let (end, _) = fp.match_indices(':').nth(4)?;
    Some(&fp[..end])
}

// Publication hard-links the old inode before rename. Link count changes ctime,
// so compare device, inode, size and both parts of mtime, never just the name.
pub(super) fn quality_backup(path: &Path, prior: &str) -> bool {
    let Some((end, _)) = prior.match_indices(':').nth(4) else {
        return false;
    };
    let Some(entries) = path.parent().and_then(|dir| dir.read_dir().ok()) else {
        return false;
    };
    entries.flatten().any(|entry| {
        subscription_core::upgrade_backup(&entry.file_name().to_string_lossy())
            && entry.metadata().is_ok_and(|meta| {
                meta.is_file() && crate::media::version(&meta).starts_with(&prior[..=end])
            })
    })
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

async fn inventory(
    conn: &mut AsyncPgConnection,
    files: &[Value],
    stored: Vec<db::ValueRow>,
) -> diesel::QueryResult<()> {
    let ids: HashMap<_, _> = stored
        .iter()
        .map(|r| {
            (
                r.data["path"].as_str().unwrap(),
                r.data["id"].as_str().unwrap(),
            )
        })
        .collect();
    let keys: Vec<_> = ids.values().copied().collect();
    for table in ["catalog_content", "catalog_track", "detected_segment"] {
        sql_query(format!(
            "DELETE FROM mymedia.{table} WHERE item_id=ANY($1::uuid[])"
        ))
        .bind::<Array<Text>, _>(&keys)
        .execute(conn)
        .await?;
    }
    sql_query("DELETE FROM mymedia.probe_property p USING mymedia.catalog_item c WHERE p.item_id=c.id AND c.id=ANY($1::uuid[])
        AND (p.path[1]<>'generatedSubtitle' OR c.generated_subtitle_digest IS NULL)").bind::<Array<Text>,_>(&keys).execute(conn).await?;
    let mut tracks = vec![];
    let mut contents = vec![];
    let mut marks = vec![];
    let mut track_extra = vec![];
    let mut content_extra = vec![];
    let mut extra = vec![];
    for file in files {
        let id = ids[file["path"].as_str().unwrap()];
        for (i, v) in file["contents"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            contents.push(json!([
                id,
                i + 1,
                v["title"],
                v["group"],
                v["line"],
                v["startMs"]
            ]));
            properties(
                &mut content_extra,
                id,
                i,
                v,
                &["title", "group", "line", "startMs"],
            );
        }
        let info = &file["media_info"];
        for (i, v) in info["tracks"].as_array().into_iter().flatten().enumerate() {
            tracks.push(json!([
                id,
                i + 1,
                v["kind"],
                v["codec"],
                v["profile"],
                v["language"],
                v["title"],
                v["channels"],
                v["rate"],
                v["bitrate"],
                v.get("profile").is_some()
            ]));
            properties(
                &mut track_extra,
                id,
                i,
                v,
                &[
                    "kind", "codec", "profile", "language", "title", "channels", "rate", "bitrate",
                ],
            );
        }
        let mut other = info.clone();
        if let Some(obj) = other.as_object_mut() {
            obj.retain(|k, v| {
                v.is_null() || (k != "tracks" && !db::probe::COLUMNS.iter().any(|x| x.0 == k))
            });
            if let Some(Value::Object(segments)) = obj.get_mut("segments") {
                for kind in ["op", "ed", "recap", "preview"] {
                    if let Some(m) = segments.remove(kind) {
                        marks.push(json!([
                            id,
                            kind,
                            m["start"],
                            m["end"],
                            m["source"],
                            m["locked"]
                        ]));
                    }
                }
                if segments.is_empty() {
                    obj.remove("segments");
                }
            }
            db::properties(&mut extra, &[json!(id)], &other);
        }
    }
    db::insert(
        conn,
        "INSERT INTO mymedia.catalog_content(item_id,position,title,section,line,start_ms)",
        &["uuid", "integer", "text", "text", "bigint", "bigint"],
        &contents,
    )
    .await?;
    db::insert(conn,"INSERT INTO mymedia.catalog_track(item_id,position,kind,codec,profile,language,title,channels,rate,bitrate,profile_provided)",
        &["uuid","integer","text","text","text","text","text","integer","text","text","boolean"],&tracks).await?;
    db::insert(
        conn,
        "INSERT INTO mymedia.detected_segment(item_id,kind,starts,ends,source,locked)",
        &["uuid", "text", "numeric", "numeric", "text", "boolean"],
        &marks,
    )
    .await?;
    db::insert(conn,"INSERT INTO mymedia.track_property(item_id,position,ordinal,path,kind,string_value,number_value,boolean_value)",&["uuid","integer","integer","text[]","text","text","numeric","boolean"],&track_extra).await?;
    db::insert(conn,"INSERT INTO mymedia.content_property(item_id,position,ordinal,path,kind,string_value,number_value,boolean_value)",&["uuid","integer","integer","text[]","text","text","numeric","boolean"],&content_extra).await?;
    db::insert(conn,"INSERT INTO mymedia.probe_property(item_id,ordinal,path,kind,string_value,number_value,boolean_value)",&["uuid","integer","text[]","text","text","numeric","boolean"],&extra).await
}
fn properties(out: &mut Vec<Value>, id: &str, i: usize, v: &Value, keys: &[&str]) {
    let mut other = v.clone();
    if let Some(obj) = other.as_object_mut() {
        obj.retain(|k, v| v.is_null() || !keys.contains(&k.as_str()));
        db::properties(out, &[json!(id), json!(i + 1)], &other);
    }
}

async fn initialize(
    conn: &mut AsyncPgConnection,
    lease: &Lease,
    files: &[Value],
) -> diesel::QueryResult<Vec<(Value, Value)>> {
    let libraries =
        sql_query("SELECT roots FROM mymedia.library WHERE NOT retired AND id<>$1::uuid")
            .bind::<Text, _>(&lease.library)
            .load::<db::ValueRow>(conn)
            .await?;
    let roots: Vec<_> = libraries
        .iter()
        .flat_map(|l| {
            l.data["roots"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
        })
        .collect();
    let keys = files
        .iter()
        .enumerate()
        .map(|(i, file)| {
            let (reuse, tag) = scan::candidates(file);
            json!([i, file["path"], file["title"], reuse, tag])
        })
        .collect::<Vec<_>>();
    let rows = db::batch(
        include_str!("evidence.sql"),
        &[json!(lease.library), json!(lease.id)],
        &["integer", "text", "text", "boolean", "text"],
        &keys,
    )?
    .load::<db::ValueRow>(conn)
    .await?;
    let mut groups: Vec<Vec<Value>> = vec![vec![]; files.len()];
    for row in rows {
        let index = row.data["idx"]
            .as_u64()
            .ok_or(diesel::result::Error::RollbackTransaction)? as usize;
        groups[index].push(row.data);
    }
    files
        .iter()
        .zip(groups)
        .map(|(file, group)| {
            let status = group
                .first()
                .ok_or(diesel::result::Error::RollbackTransaction)?;
            let arrival = Arrival {
                trigger: status["trigger_kind"].as_str().unwrap_or_default(),
                kind: file["kind"].as_str().unwrap_or_default(),
                title: file["title"].as_str().unwrap_or_default(),
                episode: file["episode"].as_str().unwrap_or_default(),
                path: file["path"].as_str().unwrap_or_default(),
                problem: file["problem"].as_str().unwrap_or_default(),
                has_rule: status["has_rule"] == true,
                shared: roots.iter().any(|r| {
                    file["path"].as_str().is_some_and(|path| {
                        path.strip_prefix(*r).is_some_and(|s| s.starts_with('/'))
                    })
                }),
            };
            let note = if file["organized"] != true
                && crate::ingestion::files::auto::organize_new()
                && arrival.organize()
            {
                media_organizer_core::PENDING_INTAKE
            } else {
                ""
            };
            let prior = scan::remember(file, &group);
            let info = &file["media_info"];
            let plan = scan::reconcile(file, status, &prior);
            let mut values = json!([
                file["path"],
                file["source"],
                plan.series,
                plan.year,
                Uuid::new_v4().to_string(),
                note,
                file["fp"],
                plan.season,
                plan.episode,
                file["info"],
                file["problem"],
                info.is_object(),
                info["segments"].is_object(),
                info["tracks"].is_array(),
                status["prior_id"],
                plan.refresh
            ]);
            let values_mut = values.as_array_mut().unwrap();
            values_mut.extend(
                db::probe::COLUMNS
                    .iter()
                    .map(|(name, _, _)| info[name].clone()),
            );
            values_mut.extend([json!(plan.keep_claim), json!(plan.preserve)]);
            Ok((prior["attributes"].clone(), values))
        })
        .collect()
}

// A volume without extended attributes can still return final paths over
// RPC. Only query new files on subscription mounts, before taking a DB lease.
async fn resolve_deliveries(root: &str, rows: &mut [Value]) {
    let keys = rows
        .iter()
        .filter(|row| row["organized"] == false)
        .filter_map(|row| subscription_core::path_key(row["fp"].as_str()?))
        .map(|key| (key.to_owned(), Value::Bool(true)))
        .collect::<serde_json::Map<_, _>>();
    if keys.is_empty() {
        return;
    }
    let Some(paths) = crate::subscriptions::exchange("organizedPaths", Value::Object(keys)).await
    else {
        return;
    };
    for row in rows.iter_mut().filter(|row| row["organized"] == false) {
        if let Some(key) = row["fp"].as_str().and_then(subscription_core::path_key)
            && let Some(relative) = paths[key].as_str()
            && let Some(path) = row["path"].as_str()
            && Path::new(path).strip_prefix(root) == Ok(Path::new(relative))
        {
            row["organized"] = json!(true);
        }
    }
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
    if crate::ingestion::files::auto::organize_new() {
        resolve_deliveries(root, rows).await;
    }
    let mut c = db::connection(pool).await?;
    let upgrades: Vec<_> = rows
        .iter()
        .filter(|file| !file["upgrade_from"].is_null())
        .map(|file| json!([file["path"], file["upgrade_from"]]))
        .collect();
    let n = (*c)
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
            // The refresh_reset trigger clears suspended jobs on any new fingerprint.
            // Keep the user's queue controls under the same row lock as the swap.
            let controls = if upgrades.is_empty() {
                vec![]
            } else {
                db::batch("SELECT c.id::text, c.refresh_hold,c.refresh_failures
                    FROM mymedia.catalog_item c JOIN (VALUES ($2::text, $3::text)) x(path,fp)
                    ON c.path=x.path AND c.fingerprint=x.fp WHERE library_id=$1::uuid
                    AND (refresh_hold IS NOT NULL OR refresh_failures<>0) FOR UPDATE OF c",
                    &[json!(l.library)],&["text","text"],&upgrades)?
                    .load::<QueueControl>(conn).await?
            };
            let (attributes,plans):(Vec<_>,Vec<_>)=initialize(conn,l,rows).await?.into_iter().unzip();
            let args=[json!(l.id),json!(l.token),json!(l.library),json!(root),json!(rules_version)];
            let mut types=vec!["text","text","text","text","uuid","text","text","text","text","text","text","boolean","boolean","boolean","uuid","boolean"];
            types.extend(db::probe::COLUMNS.iter().map(|x|x.2));
            types.extend(["boolean","boolean"]);
            let stored=db::batch(include_str!("flush.sql"),&args,&types,&plans)?
                .load::<db::ValueRow>(conn).await?;
            let n=stored.len();
            if n!=rows.len(){return Err(diesel::result::Error::RollbackTransaction);}
            let new_ids=stored.iter().map(|v|v.data["id"].as_str().unwrap()).collect::<std::collections::HashSet<_>>();
            let arrivals = plans.iter()
                .filter(|p| p[5] == media_organizer_core::PENDING_INTAKE)
                .filter_map(|p| p[4].as_str().filter(|id| new_ids.contains(id)))
                .collect::<Vec<_>>();
            crate::ingestion::files::auto::await_title(conn, &arrivals).await?;
            let changes=plans.iter().zip(attributes).filter(|(p,v)|v.is_object() && new_ids.contains(p[4].as_str().unwrap())).map(|(p,v)|(p[4].clone(),v)).collect::<Vec<_>>();
            db::catalog::store(conn,&changes).await?;
            inventory(conn,rows,stored).await?;
            for row in controls {
                sql_query("UPDATE mymedia.catalog_item SET refresh_hold=$2, refresh_failures=$3 WHERE id=$1::uuid")
                    .bind::<Text,_>(&row.id)
                    .bind::<Nullable<Text>,_>(&row.refresh_hold)
                    .bind::<Integer,_>(row.refresh_failures).execute(conn).await?;
            }
            queue_subtitles(conn, l, root, rows, false).await?;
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
    batch: &[Value],
    recheck: bool,
) -> diesel::QueryResult<()> {
    if std::env::var("MYMEDIA_AUTO_CAPTION_REVIEW").as_deref() != Ok("1") {
        return Ok(());
    }
    let args = [
        json!(lease.id),
        json!(lease.library),
        json!(root),
        json!(library::auto_import_for(root)),
        json!(library::private_auto_captions(root)),
        json!(recheck),
    ];
    for part in batch.chunks(500) {
        let rows = part
            .iter()
            .map(|v| {
                json!([
                    v["path"],
                    v["arrival"],
                    v["previous_fp"],
                    v["timing_source"],
                    v["upgrade_from"]
                ])
            })
            .collect::<Vec<_>>();
        db::batch(
            &db::subtitle_filters::render(include_str!("subtitles.sql")),
            &args,
            &["text", "boolean", "text", "text", "text"],
            &rows,
        )?
        .execute(conn)
        .await?;
    }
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
    ), gone AS (
        UPDATE mymedia.catalog_item c SET missing_since=COALESCE(c.missing_since,now()),held=(c.id=ANY($5::text[]::uuid[])),
          removed=NOT (c.id=ANY($5::text[]::uuid[])) AND (v.manual OR coalesce(c.missing_since<now()-interval '30 seconds',false)),
          claim=NULL,revision=c.revision+1
        FROM valid v
        WHERE c.library_id=v.library_id AND (c.id=ANY($4::text[]::uuid[]) OR c.id=ANY($5::text[]::uuid[])) AND NOT c.removed
          AND (c.missing_since IS NULL OR c.held<>(c.id=ANY($5::text[]::uuid[])) OR
               (NOT (c.id=ANY($5::text[]::uuid[])) AND (v.manual OR c.missing_since<now()-interval '30 seconds')))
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
