use super::{Action, Confirm, Intent, Selection, execute, prepare, save};
use crate::infrastructure::db::condition::expr;
use crate::library::{auto_import, subscription_root};
use crate::subscriptions::host;
use crate::{infrastructure::db, infrastructure::db::Database, infrastructure::db::TupleRow};
use diesel::{
    OptionalExtension, sql_query,
    sql_types::{Array, BigInt, Bool, Text},
};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use media_organizer_core::naming;
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

fn single_file(action: Action, scope: &str, root: usize, id: &str, revision: i64) -> Intent {
    Intent {
        action,
        scope: scope.to_owned(),
        root,
        items: vec![Selection {
            id: id.to_owned(),
            revision,
        }],
        track: None,
        delete_subscriptions: false,
    }
}

async fn stage(pool: &db::Db, id: &str, intent: Intent) -> db::Result<Value> {
    let plan = prepare(pool, id, &intent).await?;
    save(pool, id, plan, json!(intent), None, false).await
}

async fn tick(pool: &db::Db) -> db::Result<()> {
    let criteria = naming::Automatic {
        explicit: expr("o.source=c.root"),
        no_rule: expr("o.library_id IS NULL"),
        enabled: expr("$1"),
        default_library: expr("l.kind=$2"),
        other_action: expr("r.action<>$3"),
        structured: expr("NOT starts_with(l.naming,$4)"),
        private: expr("c.provider=$5"),
        at_root: expr("c.path=c.root||'/'||regexp_replace(c.path,'^.*/','')"),
    }
    .eligible()
    .0;
    let row=sql_query(format!("WITH candidate AS (
 SELECT c.id,c.fingerprint,c.revision,c.library_id,r.action,array_position(l.roots,r.target)-1 dest,r.since
 FROM mymedia.catalog_item c JOIN mymedia.library l ON c.library_id=l.id
 LEFT JOIN mymedia.organize_rule o ON o.library_id=l.id
 CROSS JOIN LATERAL (SELECT coalesce(o.action,$3) action,coalesce(o.source,c.root) source,
   coalesce(o.target,c.root) target,coalesce(o.since,'epoch'::timestamptz) since) r
 LEFT JOIN mymedia.organize_attempt a ON a.item_id=c.id AND a.fingerprint=c.fingerprint
 WHERE {criteria} AND NOT l.retired AND NOT c.removed AND NOT c.held AND c.problem='' AND c.missing_since IS NULL
 AND c.added_at>r.since AND c.added_at<now()-interval '2 minutes' AND c.note='已采集' AND c.claim IS NULL
 AND c.refresh_hold IS NULL AND r.source=ANY(l.roots) AND r.target=ANY(l.roots) AND cardinality(l.unavailable)=0
 AND (a.item_id IS NULL OR (a.result='等待复查' AND a.updated<now()-interval '30 minutes'))
 AND NOT EXISTS(SELECT FROM mymedia.scan WHERE library_id=l.id AND status='running')
 AND mymedia.in_window('file') AND mymedia.work_ready('file') ORDER BY c.added_at LIMIT 1 FOR UPDATE OF c SKIP LOCKED),
 reserved AS (INSERT INTO mymedia.organize_attempt(item_id,fingerprint,result) SELECT id,fingerprint,'等待复查' FROM candidate
 ON CONFLICT(item_id,fingerprint) DO UPDATE SET updated=now() RETURNING *)
 SELECT c.library_id, c.id, c.fingerprint, c.since, c.action, c.dest, c.revision FROM candidate c JOIN reserved a ON c.id=a.item_id"))
 .bind::<Bool,_>(auto_import()).bind::<Text,_>(naming::DEFAULT_LIBRARY).bind::<Text,_>(naming::MOVE).bind::<Text,_>(naming::FLAT_PREFIX).bind::<Text,_>(naming::PRIVATE).get_result::<TupleRow>(&mut *db::connection(pool).await?).await.optional().map_err(db::offline)?;
    let Some(row) = row else { return Ok(()) };
    let (lib, id, fp, since, action, root, revision): (
        String,
        String,
        String,
        String,
        Action,
        usize,
        i64,
    ) = serde_json::from_value(row.data).map_err(db::offline)?;
    let scope = naming::automatic_scope(action == Action::Move);
    let intent = single_file(action, scope, root, &id, revision);
    let plan = match stage(pool, &lib, intent).await {
        Ok(p) => p,
        Err(_) => return Ok(()),
    };
    let token = plan["token"].as_str().ok_or_else(super::stale)?.to_owned();
    let n=sql_query("UPDATE mymedia.organize_attempt SET result='执行中',updated=now() WHERE item_id=$1::uuid AND fingerprint=$2
 AND EXISTS(SELECT FROM mymedia.file_plan p JOIN mymedia.library l ON p.library_id=l.id
 LEFT JOIN mymedia.organize_rule r ON r.library_id=l.id
 WHERE p.id=$3::uuid AND p.plan_roots=l.roots
 AND ((p.plan_scope='private' AND r.library_id IS NULL)
 OR (r.since=$4::timestamptz AND r.target=l.roots[p.target_root+1])))")
 .bind::<Text,_>(&id).bind::<Text,_>(&fp).bind::<Text,_>(&token).bind::<Text,_>(since).execute(&mut db::connection(pool).await?).await.map_err(db::offline)?;
    if n == 1 {
        let result = execute(
            pool,
            lib,
            Confirm {
                token,
                confirm: "确认执行".into(),
            },
        )
        .await;
        sql_query("UPDATE mymedia.organize_attempt SET result=$3,updated=now() WHERE item_id=$1::uuid AND fingerprint=$2")
 .bind::<Text,_>(id).bind::<Text,_>(fp).bind::<Text,_>(if result.is_ok(){"已完成"}else{"请复核文件操作记录"}).execute(&mut db::connection(pool).await?).await.map_err(db::offline)?;
    }
    Ok(())
}

pub(crate) fn organize_new() -> bool {
    std::env::var("MYMEDIA_AUTO_ORGANIZE").as_deref() != Ok("0")
}

// Release the metadata worker while retaining a one-shot intake request for
// this exact new file. A later refresh or an undo must never enqueue a move.
pub(in crate::ingestion) async fn await_title(
    conn: &mut AsyncPgConnection,
    ids: &[&str],
) -> diesel::QueryResult<()> {
    if ids.is_empty() {
        return Ok(());
    }
    sql_query(db::projection::render(
        "WITH waiting AS (
          UPDATE mymedia.catalog_item c SET note='' FROM mymedia.library l
          WHERE c.id=ANY($1::uuid[]) AND c.library_id=l.id AND c.note=@{pending_intake}
          AND split_part(l.language,'-',1)='zh' AND l.kind IN ('movie','series','anime')
          AND c.provider NOT IN (@{private},'local') AND l.provider NOT IN (@{private},'local')
          RETURNING c.id,c.fingerprint)
        INSERT INTO mymedia.organize_attempt(item_id,fingerprint,result)
        SELECT id,fingerprint,@{await_title} FROM waiting",
    ))
    .bind::<Array<Text>, _>(ids)
    .execute(conn)
    .await?;
    Ok(())
}

// A scan can observe a published file before the writer commits its receipt.
// Keep the existing durable intake request until that exact version is known.
async fn delivered(root: String, path: String, fp: String) -> Option<bool> {
    let Some(owner) = host::local() else {
        return (!host::pending()).then_some(false);
    };
    tokio::task::spawn_blocking(move || {
        if !subscription_root(Path::new(&root)) {
            return Some(false);
        }
        Some(owner.organized_paths()?.contains(&root, &path, &fp))
    })
    .await
    .ok()
    .flatten()
}

// Only newly inserted rows can enter this stage. A move retains the catalog ID,
// so neither its watch notification nor undo creates another intake job.
async fn intake(pool: &db::Db, deferred_roots: &mut Vec<String>) -> db::Result<bool> {
    let row = sql_query(db::projection::render(
        "SELECT c.library_id, c.id, c.revision, array_position(l.roots,c.root)-1 AS dest,c.fingerprint,c.root,c.path
      FROM mymedia.catalog_item c JOIN mymedia.library l ON c.library_id=l.id
      LEFT JOIN mymedia.organize_attempt a ON a.item_id=c.id AND a.fingerprint=c.fingerprint
      WHERE ((c.refresh_at<=now() AND c.note=@{pending_intake})
          OR (a.result=@{await_title} AND (NOT $1 OR @{intake_ready:c})))
      AND c.claim IS NULL AND c.root<>ALL($2::text[])
      AND NOT c.removed AND NOT c.held AND NOT l.retired AND c.missing_since IS NULL
      AND c.root=ANY(l.roots) AND NOT c.root=ANY(l.unavailable)
      AND NOT EXISTS(SELECT FROM mymedia.scan WHERE library_id=l.id AND status='running')
      AND NOT EXISTS(SELECT FROM mymedia.file_plan WHERE status='running')
      AND (NOT $1 OR (mymedia.in_window('file') AND mymedia.work_ready('file')))
      ORDER BY c.refresh_at,c.id LIMIT 1",
    ))
    .bind::<Bool, _>(organize_new())
    .bind::<Array<Text>, _>(&*deferred_roots)
    .get_result::<TupleRow>(&mut *db::connection(pool).await?)
    .await
    .optional()
    .map_err(db::offline)?;
    let Some(row) = row else { return Ok(false) };
    let (lib, id, rev, root, fp, mount, path): (
        String,
        String,
        i64,
        usize,
        String,
        String,
        String,
    ) = serde_json::from_value(row.data).map_err(db::offline)?;
    let mut reason = String::new();
    let organize = if organize_new() {
        match delivered(mount.clone(), path, fp.clone()).await {
            Some(found) => !found,
            None => {
                // All arrivals on this root share the same busy receipt writer.
                // Do not spend the whole batch retrying it ahead of unrelated roots.
                deferred_roots.push(mount);
                return Ok(true);
            }
        }
    } else {
        false
    };
    if organize {
        let intent = single_file(Action::Move, "intake", root, &id, rev);
        match stage(pool, &lib, intent).await {
            Ok(plan) => {
                let token = plan["token"].as_str().ok_or_else(super::stale)?.to_owned();
                if let Err(e) = execute(
                    pool,
                    lib,
                    Confirm {
                        token,
                        confirm: "确认执行".into(),
                    },
                )
                .await
                {
                    reason = e.message.unwrap_or_default();
                }
            }
            Err(e) => reason = e.message.unwrap_or_default(),
        }
    }
    // Leave blocked files in place without resetting a completed metadata pass.
    // A partial move is never replayed. The journal and rescan reconcile it.
    if !reason.is_empty() && reason != "没有需要变更的文件" {
        tracing::warn!(item=%id, %reason, "新文件未自动整理，保留原路径");
    }
    sql_query(db::projection::render("WITH finished AS (
        DELETE FROM mymedia.organize_attempt WHERE item_id=$1::uuid AND fingerprint=$3 AND result=@{await_title}
        ) UPDATE mymedia.catalog_item SET note='',revision=revision+1
        WHERE id=$1::uuid AND note=@{pending_intake} AND NOT removed AND revision>=$2 AND fingerprint=$3
        AND NOT EXISTS(SELECT FROM mymedia.file_plan WHERE library_id=catalog_item.library_id AND status='running')"))
        .bind::<Text,_>(id).bind::<BigInt,_>(rev).bind::<Text,_>(fp)
        .execute(&mut db::connection(pool).await?).await.map_err(db::offline)?;
    Ok(true)
}

pub(crate) async fn monitor(database: Arc<Database>) {
    let mut next = Instant::now() + Duration::from_secs(30);
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let Ok(pool) = database.ready().await else {
            continue;
        };
        let mut deferred_roots = Vec::new();
        for _ in 0..32 {
            match intake(pool, &mut deferred_roots).await {
                Ok(true) => (),
                Ok(false) => break,
                Err(_) => {
                    tracing::warn!("新文件整理暂不可用");
                    break;
                }
            }
        }
        if Instant::now() >= next {
            next = Instant::now() + Duration::from_secs(30);
            if tick(pool).await.is_err() {
                tracing::warn!("automatic organization unavailable");
            }
        }
    }
}
