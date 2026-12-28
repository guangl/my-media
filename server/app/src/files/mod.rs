pub(crate) use self::disk::retire_caption;
pub(crate) use self::disk::validate_template;
use crate::{
    db::TextRow,
    db::{self, Result, invalid, offline},
    services,
    subscriptions::removal,
};
use diesel::{
    sql_query,
    sql_types::{Bool, Nullable, Text},
};
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc};

pub(crate) mod auto;

mod comparison;
pub(crate) mod deep;
mod disk;
pub(crate) mod duplicates;
mod extraction;
pub(crate) mod periodic;

mod space;
#[cfg(test)]
mod tests;

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Action {
    Extract,
    Delete,
    Move,
    Link,
    Copy,
}
#[derive(Deserialize, Serialize)]
pub(crate) struct Selection {
    id: String,
    revision: i64,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Intent {
    action: Action,
    scope: String,
    items: Vec<Selection>,
    track: Option<usize>,
    #[serde(default, rename = "deleteSubscriptions")]
    delete_subscriptions: bool,
    #[serde(default)]
    root: usize,
}
#[derive(Deserialize)]
pub(crate) struct Confirm {
    token: String,
    confirm: String,
}

#[derive(Deserialize)]
struct Item {
    #[serde(default)]
    preserve_stem: bool,
    scope_conflict: bool,
    subscription: removal::Metadata,
    id: String,
    root: PathBuf,
    roots: Vec<String>,
    path: PathBuf,
    fingerprint: String,
    title: String,
    year: String,
    season: String,
    episode: String,
    naming: String,
    quality: String,
    tracks: Value,
    valid: bool,
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct File {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    track: Option<extraction::Track>,
    item: Option<String>,
    path: PathBuf,
    target: Option<PathBuf>,
    stamp: String,
    bytes: u64,
    #[serde(default)]
    allocated: Option<u64>,
    links: u64,
    // Include the closest existing destination directory in the confirmation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    destination_dir: Option<(PathBuf, u64, u64)>,
}
#[derive(Serialize, Deserialize, PartialEq)]
struct Plan {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    subscriptions: Vec<removal::Subscription>,
    roots: Vec<String>,
    action: Action,
    files: Vec<File>,
}

fn stale() -> connectrpc::ConnectError {
    invalid("清单无效或已过期，请重新预览")
}
async fn prepare(pool: &db::Db, id: &str, r: &Intent) -> Result<Plan> {
    if !crate::db::uuid(id)
        || (r.delete_subscriptions && r.action != Action::Delete)
        || r.items.is_empty()
        || r.items.len() > 100
        || !matches!(
            r.scope.as_str(),
            "version" | "episode" | "work" | "private" | "intake"
        )
        || r.items.iter().any(|i| !crate::db::uuid(&i.id))
    {
        return Err(stale());
    }
    let rows = sql_query(include_str!("select.sql"))
        .bind::<Text, _>(id)
        .bind::<Text, _>(json!(r.items).to_string())
        .bind::<Text, _>(&r.scope)
        .bind::<Bool, _>(r.action == Action::Delete && r.scope == "work")
        .load::<TextRow>(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
    let mut items = rows
        .iter()
        .map(|row| serde_json::from_str::<Item>(&row.data).map_err(offline))
        .collect::<Result<Vec<_>>>()?;
    if items.iter().any(|item| item.scope_conflict) {
        return Err(invalid(
            "整部作品与详情页的分集范围不一致，请核对 TMDB 编号、剧名和年份，或仅删除所选版本",
        ));
    }
    if items.is_empty() || items.len() > 1000 {
        return Err(stale());
    }
    if items
        .iter()
        .any(|item| item.path.to_str().is_some_and(crate::media::hls::manifest))
    {
        return Err(invalid("本地 HLS 清单和分片需作为整个目录管理"));
    }
    let roots = items[0].roots.clone();
    let (action, root) = (r.action, r.root);
    let intake = r.scope == "intake";
    if intake
        && (!auto::organize_new()
            || action != Action::Move
            || items.len() != 1
            || roots.get(root).map(PathBuf::from).as_ref() != Some(&items[0].root))
    {
        return Err(stale());
    }
    if r.scope == "private" {
        let [item] = items.as_mut_slice() else {
            return Err(stale());
        };
        if !crate::library::auto_import()
            || action != Action::Move
            || !item.preserve_stem
            || item.path.parent() != Some(&item.root)
            || roots.get(root).map(PathBuf::from).as_ref() != Some(&item.root)
        {
            return Err(stale());
        }
        let stem = item
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(stale)?;
        item.title = crate::metadata::harvest::private_organized_stem(stem).to_owned();
        item.naming = "{title}/{title}{clean}".into();
        item.episode.clear();
    }
    let track = r.track;
    let source = r.items[0].id.clone();
    if (action == Action::Extract) != track.is_some() || (track.is_some() && r.scope != "version") {
        return Err(stale());
    }
    let subscriptions = if r.delete_subscriptions {
        let sources = items
            .iter()
            .map(|item| removal::Source {
                metadata: &item.subscription,
                path: &item.path,
                root: &item.root,
                season: &item.season,
                episode: &item.episode,
                fingerprint: &item.fingerprint,
            })
            .collect::<Vec<_>>();
        removal::preview(&sources).await?
    } else {
        Vec::new()
    };
    let files = tokio::task::spawn_blocking(move || match track {
        Some(index) => Ok(vec![extraction::plan(&items, &source, index)?]),
        None if intake => disk::intake(items, root),
        None => disk::plan(items, action, root),
    })
    .await
    .map_err(offline)??;
    Ok(Plan {
        subscriptions,
        action,
        roots,
        files,
    })
}
// Check both ends, including undo plans whose destination may be on a different mount.
const ONLINE: &str = "NOT EXISTS (SELECT FROM unnest(l.unavailable) u(root)
    CROSS JOIN jsonb_array_elements(p.manifest->'files') f
    WHERE starts_with(f->>'path',rtrim(u.root,'/')||'/')
       OR starts_with(f->>'target',rtrim(u.root,'/')||'/'))";

async fn verify(pool: &db::Db, plan: Arc<Plan>) -> Result<Arc<Vec<PathBuf>>> {
    let protected = Arc::new(
        services::torrents(pool, "all")
            .await
            .map_err(|_| invalid("下载器不可用，暂缓文件操作"))?,
    );
    let list = protected.clone();
    tokio::task::spawn_blocking(move || disk::check_plan(&plan, &list))
        .await
        .map_err(offline)??;
    Ok(protected)
}
async fn save(
    pool: &db::Db,
    id: &str,
    plan: Plan,
    intent: Value,
    undo: Option<String>,
    interactive: bool,
) -> Result<Value> {
    let plan = Arc::new(plan);
    // Only a user-visible preview needs its own download check. Every actual
    // execution revalidates the paths against a fresh list under the lease.
    if interactive {
        verify(pool, plan.clone()).await?;
    }
    let (reclaimable, exclusive) = space::estimate(&plan).await;
    let row = sql_query(
        format!("INSERT INTO mymedia.file_plan(library_id,intent,manifest,undo_of)
 SELECT id,$2::jsonb,$3::jsonb,$4::uuid FROM mymedia.library l CROSS JOIN (SELECT $3::jsonb manifest) p
 WHERE l.id=$1::uuid AND NOT l.retired AND {ONLINE}
 RETURNING id::text AS data"),
    )
    .bind::<Text, _>(id)
    .bind::<Text, _>(intent.to_string())
    .bind::<Text, _>(json!(*plan).to_string())
    .bind::<Nullable<Text>, _>(undo)
    .get_result::<TextRow>(&mut db::connection(pool).await?)
    .await
    .map_err(|e| match e {
        diesel::result::Error::NotFound => stale(),
        error => offline(error),
    })?;
    Ok(
        json!({"token":row.data,"files":plan.files,"action":plan.action,"bytes":plan.files.iter().map(|f|f.bytes).sum::<u64>(),
   "reclaimable":reclaimable,"exclusive":exclusive,"subscriptions":removal::labels(&plan.subscriptions)}),
    )
}
pub(crate) async fn preview(pool: &db::Db, id: &str, r: Intent) -> Result<Value> {
    let plan = prepare(pool, id, &r).await?;
    save(pool, id, plan, json!(r), None, true).await
}
pub(crate) async fn undo(pool: &db::Db, id: &str, original: String) -> Result<Value> {
    let row=sql_query("SELECT json_build_object('action',CASE WHEN manifest->>'action'='move' THEN 'move' ELSE 'delete' END,
 'roots',manifest->'roots','files',completed)::text data FROM mymedia.file_plan WHERE library_id=$1::uuid AND id=$2::uuid
 AND EXISTS(SELECT FROM mymedia.library l WHERE l.id=$1::uuid AND NOT retired
      AND l.roots=ARRAY(SELECT jsonb_array_elements_text(manifest->'roots')))
 AND status='done' AND undo_of IS NULL AND manifest->>'action'<>'delete' AND NOT EXISTS (
 SELECT FROM mymedia.file_plan WHERE undo_of=$2::uuid AND status IN ('done','running'))")
 .bind::<Text,_>(id).bind::<Text,_>(&original).get_result::<TextRow>(&mut db::connection(pool).await?).await.map_err(|_|stale())?;
    let mut plan: Plan = serde_json::from_str(&row.data).map_err(offline)?;
    // Older completed moves predate directory identity checks. Only a new
    // preview may establish their destination, never a pending confirmation.
    if plan.action == Action::Move {
        plan = tokio::task::spawn_blocking(move || {
            for f in &mut plan.files {
                if f.destination_dir.is_none() {
                    f.destination_dir = Some(disk::destination_dir(
                        f.target.as_deref().ok_or_else(stale)?,
                    )?);
                }
            }
            Ok::<Plan, connectrpc::ConnectError>(plan)
        })
        .await
        .map_err(offline)??;
    }
    save(pool, id, plan, json!({}), Some(original), true).await
}
pub(crate) async fn history(c: &mut db::Conn, id: &str) -> Result<Value> {
    let row=sql_query("SELECT coalesce(json_agg(t),'[]')::text data FROM (
 SELECT p.id,p.updated,p.status,p.message,p.manifest->>'action' AS action,jsonb_array_length(p.completed) AS count,
 p.status='done' AND p.undo_of IS NULL AND p.manifest->>'action'<>'delete' AND NOT EXISTS(
 SELECT FROM mymedia.file_plan u WHERE u.undo_of=p.id AND u.status IN ('done','running')) AS reversible,
 (SELECT json_agg(json_build_object('path',f->>'path','target',f->>'target')) FROM jsonb_array_elements(p.manifest->'files') f) files
 FROM mymedia.file_plan p WHERE p.library_id=$1::uuid AND status<>'preview' ORDER BY updated DESC LIMIT 50) t")
 .bind::<Text,_>(id).get_result::<TextRow>(c).await.map_err(offline)?;
    serde_json::from_str(&row.data).map_err(offline)
}

pub(crate) async fn execute(pool: &db::Db, id: String, r: Confirm) -> Result<Value> {
    if !crate::db::uuid(&id) || !crate::db::uuid(&r.token) {
        return Err(stale());
    }
    let pool = pool.clone();
    tokio::spawn(async move {
        // Keep a transaction-scoped lease while the independent journal commits.
        // Losing the process releases the lease, never replays an unlink.
        let mut guard = db::connection(&pool).await?;
        guard
            .transaction::<_, diesel::result::Error, _>(async |conn| {
                let locked = sql_query("SELECT pg_try_advisory_xact_lock(484917304)::text data")
                    .get_result::<TextRow>(conn)
                    .await?;
                if locked.data != "true" {
                    return Err(diesel::result::Error::RollbackTransaction);
                }
                Ok(claim_and_run(&pool, conn, id, r).await)
            })
            .await
            .map_err(|_| invalid("另有文件操作正在执行"))?
    })
    .await
    .map_err(offline)?
}

pub(crate) async fn recover(pool: &db::Db) -> Result<()> {
    let mut c = db::connection(pool).await?;
    sql_query("WITH lease AS MATERIALIZED (SELECT pg_try_advisory_xact_lock(484917304) locked), ended AS (
       UPDATE mymedia.file_plan SET status='interrupted',updated=now(),message='上次操作中断，请核实原路径、目标及隐藏目录 .mymedia-'||id::text||' 后重新预览'
       WHERE status='running' AND (SELECT locked FROM lease) RETURNING library_id
    ) UPDATE mymedia.library SET dirty_at=now() WHERE id IN (SELECT library_id FROM ended)")
      .execute(&mut c).await.map_err(offline)?;
    sql_query("DELETE FROM mymedia.file_plan WHERE status='preview' AND created<now()-interval '10 minutes'")
      .execute(&mut c).await.map_err(offline)?;
    Ok(())
}
async fn claim_and_run(
    pool: &db::Db,
    lease: &mut AsyncPgConnection,
    id: String,
    r: Confirm,
) -> Result<Value> {
    let row=db::connection(pool).await?.transaction::<_,diesel::result::Error,_>(async |conn|{
      sql_query("SELECT pg_advisory_xact_lock(484917303)").execute(conn).await?;
      sql_query("SELECT id FROM mymedia.library WHERE id=$1::uuid FOR UPDATE").bind::<Text,_>(&id).execute(conn).await?;
    sql_query(format!("UPDATE mymedia.file_plan p SET status='running',updated=now() FROM mymedia.library l
  WHERE l.id=p.library_id AND NOT l.retired AND p.id=$1::uuid AND p.library_id=$2::uuid AND p.status='preview' AND (SELECT mymedia.work_ready('file'))
  AND {ONLINE} AND l.roots=ARRAY(SELECT jsonb_array_elements_text(p.manifest->'roots'))
  AND p.created>now()-interval '10 minutes' AND $3=CASE WHEN manifest->>'action'='delete' THEN '确认永久删除' ELSE '确认执行' END
  AND NOT EXISTS(SELECT FROM mymedia.scan WHERE library_id=l.id AND status='running')
  AND NOT EXISTS(SELECT FROM mymedia.file_plan u WHERE u.undo_of=p.undo_of AND u.status='done')
  RETURNING jsonb_build_array(p.manifest,p.intent,p.undo_of)::text AS data"))
 .bind::<Text,_>(&r.token).bind::<Text,_>(&id).bind::<Text,_>(r.confirm)
 .get_result::<TextRow>(conn).await
   }).await.map_err(|_|stale())?;
    let outcome = run(pool, lease, &id, &r.token, &row.data).await;
    let (status, message) = match &outcome {
        Ok(_) => ("done", String::new()),
        Err(e) => ("stopped", e.to_string()),
    };
    let finished = sql_query("WITH changed AS (UPDATE mymedia.file_plan SET status=$2,message=$3,updated=now() WHERE id=$1::uuid AND status='running' RETURNING library_id)
    UPDATE mymedia.library SET dirty_at=now() WHERE id IN (SELECT library_id FROM changed) AND NOT retired")
    .bind::<Text,_>(&r.token).bind::<Text,_>(status).bind::<Text,_>(message)
    .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    if finished != 1 {
        return Err(invalid("文件操作已中断，请核实磁盘状态后重新预览"));
    }
    outcome
}

async fn run(
    pool: &db::Db,
    lease: &mut AsyncPgConnection,
    id: &str,
    token: &str,
    data: &str,
) -> Result<Value> {
    let (plan, intent, undo): (Plan, Value, Option<String>) =
        serde_json::from_str(data).map_err(offline)?;
    if undo.is_none()
        && prepare(pool, id, &serde_json::from_value(intent).map_err(offline)?).await? != plan
    {
        return Err(stale());
    }
    let plan = Arc::new(plan);
    let protected = verify(pool, plan.clone()).await?;
    if plan.action == Action::Move {
        // A missing or held catalog entry still owns its path. Reject the
        // batch before moving any sidecars, even if the file is absent.
        let occupied = sql_query(
            "SELECT EXISTS(SELECT FROM mymedia.catalog c
              JOIN jsonb_array_elements($2::jsonb) f ON c.path=f->>'target'
              WHERE c.library_id=$1::uuid AND NOT c.removed AND f->>'item' IS NOT NULL)::text data",
        )
        .bind::<Text, _>(id)
        .bind::<Text, _>(json!(plan.files).to_string())
        .get_result::<TextRow>(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
        if occupied.data == "true" {
            return Err(invalid("目标路径仍有媒体条目，请先核对并重新扫描"));
        }
    }
    for f in &plan.files {
        let output = if plan.action == Action::Extract {
            let output = extraction::extract(f).await?;
            verify(pool, plan.clone()).await?;
            Some(output)
        } else {
            None
        };
        // Probe the connection holding the transaction lock, not a replacement
        // from the pool. Recovery may already have retired this operation.
        sql_query(
            format!("SELECT p.id::text data FROM mymedia.file_plan p JOIN mymedia.library l ON l.id=p.library_id
            WHERE p.id=$1::uuid AND p.status='running' AND NOT l.retired AND {ONLINE}"),
        )
        .bind::<Text, _>(token)
        .get_result::<TextRow>(&mut *lease)
        .await
        .map_err(offline)?;
        let (p, item, list) = (plan.clone(), f.clone(), protected.clone());
        let stage = format!(".mymedia-{token}");
        let result =
            tokio::task::spawn_blocking(move || disk::apply(&p, &item, &list, &stage, output))
                .await
                .map_err(offline)??;
        let mut c = db::connection(pool).await?;
        let recorded = sql_query("UPDATE mymedia.file_plan SET completed=completed||jsonb_build_array($2::jsonb),updated=now() WHERE id=$1::uuid AND status='running'")
      .bind::<Text,_>(token).bind::<Text,_>(json!(result).to_string()).execute(&mut c).await.map_err(offline)?;
        if recorded != 1 {
            return Err(invalid("文件操作已中断，请核实磁盘状态后重新预览"));
        }
        if f.item.is_some() && plan.action == Action::Move {
            let old = f.path.to_string_lossy().into_owned();
            let hint = plan
                .roots
                .iter()
                .find(|r| f.path.starts_with(r))
                .and_then(|root| crate::metadata::tmdb_hint(&old, root))
                .unwrap_or("");
            let new = result.path.to_string_lossy().into_owned();
            let root = plan
                .roots
                .iter()
                .find(|r| result.path.starts_with(r))
                .ok_or_else(stale)?;
            c.transaction::<_,diesel::result::Error,_>(async |conn|{
               let fp=sql_query("SELECT fingerprint data FROM mymedia.catalog WHERE library_id=$1::uuid AND path=$2 AND NOT removed FOR UPDATE")
                .bind::<Text,_>(id).bind::<Text,_>(&old).get_result::<TextRow>(conn).await?.data;
               // Undoing a scanned copy/link leaves a removed row. Preserve
               // its ID and history but release its unique path transactionally.
               sql_query("WITH retired AS (
                     UPDATE mymedia.catalog SET path=path||'/.mymedia-removed-'||id::text,revision=revision+1
                     WHERE library_id=$1::uuid AND path=$2 AND removed RETURNING id,path
                  ) UPDATE mymedia.media_file f SET path=r.path FROM retired r,mymedia.edition e
                    WHERE e.media_id=r.id AND f.edition_id=e.id AND f.path=$2")
                .bind::<Text,_>(id).bind::<Text,_>(&new).execute(conn).await?;
               let count=sql_query(include_str!("../scanner/relocate.sql"))
                  .bind::<Text,_>(id).bind::<Text,_>(&old).bind::<Text,_>(&new).bind::<Text,_>(&fp).execute(conn).await?;
               if count!=1{return Err(diesel::result::Error::RollbackTransaction)}
               // The verified rename can change ctime. Move only tasks for that
               // exact file version, preserving pauses, cancellations and digests.
               sql_query("WITH moved AS (
                  UPDATE mymedia.catalog SET root=$3,revision=revision+1,claim=NULL,fingerprint=$4,
                    fields=CASE WHEN $5='' THEN fields ELSE fields||jsonb_build_object('_tmdbHint',$5::text) END
                  WHERE library_id=$1::uuid AND path=$2 RETURNING id,fingerprint
                )
                UPDATE mymedia.subtitle_job j SET version=m.fingerprint,
                  status=CASE WHEN j.status='running' THEN 'queued' ELSE j.status END,
                  lease=NULL,updated=now()
                FROM moved m WHERE j.item_id=m.id AND j.version=$6")
                .bind::<Text,_>(id).bind::<Text,_>(&new).bind::<Text,_>(root)
                .bind::<Text,_>(format!("{}:{}",result.stamp,fp.rsplit(':').next().unwrap_or("0")))
                .bind::<Text,_>(hint).bind::<Text,_>(&fp).execute(conn).await?;
               Ok(())
            }).await.map_err(offline)?;
        }
        if f.item.is_some() && plan.action == Action::Delete {
            sql_query("UPDATE mymedia.catalog SET removed=true,revision=revision+1,claim=NULL,refresh_at=NULL WHERE library_id=$1::uuid AND path=$2 AND NOT removed")
         .bind::<Text,_>(id).bind::<Text,_>(f.path.to_string_lossy().into_owned()).execute(&mut c).await.map_err(offline)?;
        }
    }
    let completed = plan.files.len();
    if plan.action == Action::Delete {
        let checked = plan.clone();
        tokio::task::spawn_blocking(move || disk::verify_deleted(&checked))
            .await
            .map_err(offline)??;
        let mut receipt = json!({"completed":completed, "verifiedDelete":token});
        if undo.is_none() && !plan.subscriptions.is_empty() {
            removal::execute(&plan.subscriptions).await?;
            receipt["deletedSubscriptions"] = json!(plan.subscriptions.len());
        }
        return Ok(receipt);
    }
    Ok(json!({"completed":completed}))
}
