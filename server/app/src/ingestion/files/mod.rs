pub(crate) use self::disk::retire_caption;
pub(crate) use self::disk::validate_template;
use crate::infrastructure::db::ValueRow;
use crate::{
    infrastructure::db::TextRow,
    infrastructure::db::{self, Result, invalid, offline},
    infrastructure::services,
    subscriptions::removal,
};
use diesel::{
    sql_query,
    sql_types::{Array, Bool, Nullable, Text},
};
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};
pub(crate) use media_organizer_core::disk::Action;
use metadata_providers::fields::chinese_text;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc};

pub(crate) mod auto;

mod comparison;
pub(crate) mod deep;
mod disk;
pub(crate) mod duplicates;
mod extraction;
mod organizer;
pub(crate) mod periodic;

mod space;
#[cfg(test)]
#[path = "../../../../tests/app/ingestion/files/tests.rs"]
mod tests;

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
    #[serde(default)]
    metadata_title: bool,
    scope_conflict: bool,
    #[serde(flatten)]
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
    #[serde(default)]
    tracks: Value,
    valid: bool,
}
type File = media_organizer_core::disk::File<extraction::Track>;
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
    if !crate::infrastructure::db::uuid(id)
        || (r.delete_subscriptions && r.action != Action::Delete)
        || r.scope == "rename" && (r.action != Action::Move || r.root != 0)
        || r.items.is_empty()
        || r.items.len() > 100
        || !matches!(
            r.scope.as_str(),
            "version" | "episode" | "work" | "private" | "intake" | "rename"
        )
        || r.items
            .iter()
            .any(|i| !crate::infrastructure::db::uuid(&i.id))
    {
        return Err(stale());
    }
    let mut query = sql_query(db::values(
        &db::projection::render(include_str!("select.sql")),
        3,
        &["uuid", "bigint"],
        r.items.len(),
    ))
    .bind::<Text, _>(id)
    .bind::<Text, _>(&r.scope)
    .bind::<Bool, _>(r.action == Action::Delete && r.scope == "work")
    .into_boxed::<diesel::pg::Pg>();
    for item in &r.items {
        query = query
            .bind::<Text, _>(&item.id)
            .bind::<diesel::sql_types::BigInt, _>(item.revision);
    }
    let rows = db::connection(pool)
        .await?
        .build_transaction()
        .repeatable_read()
        .read_only()
        .run::<_, diesel::result::Error, _>(async |c| {
            let mut rows = query.load::<ValueRow>(c).await?;
            db::probe::tracks(c, &mut rows).await?;
            Ok(rows)
        })
        .await
        .map_err(offline)?;
    let mut items = rows
        .into_iter()
        .map(|mut row| {
            let v = &mut row.data;
            v["chinese_title"] = json!(v["title"].as_str().is_some_and(chinese_text));
            media_organizer_core::naming::prepare_file(v);
            serde_json::from_value::<Item>(row.data).map_err(offline)
        })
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
        item.naming = media_organizer_core::naming::private_template(&item.naming).into();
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
    let rename = r.scope == "rename";
    let planned = organizer::destinations(&items, action, intake || rename).await?;
    let files = tokio::task::spawn_blocking(move || match track {
        Some(index) => Ok(vec![extraction::plan(&items, &source, index)?]),
        None if intake => disk::intake(items, root),
        None if rename => disk::rename(items),
        None => disk::plan(items, action, root, &planned),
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
const ONLINE: &str = "NOT p.required_roots && l.unavailable";

fn file_values(file: &File) -> Value {
    let v = json!(file);
    let dir = &v["destination_dir"];
    let t = &v["track"];
    json!([
        v["path"],
        v["target"],
        v["item"],
        v["stamp"],
        v["bytes"],
        v["allocated"],
        v["links"],
        dir[0],
        dir[1],
        dir[2],
        t["video"],
        t["stamp"],
        t["stream"],
        t["format"],
        t["convert_text"]
    ])
}

fn file_rows(rows: Vec<ValueRow>) -> Value {
    rows.into_iter().map(|row|{
        let v=row.data;
        let mut file=json!({"path":v["path"],"target":v["target"],"item":v["item"],"stamp":v["stamp"],
            "bytes":v["bytes"],"allocated":v["allocated"],"links":v["links"]});
        if !v["destination_path"].is_null(){
            file["destination_dir"]=json!([v["destination_path"],v["destination_device"],v["destination_inode"]]);
        }
        if !v["track_video"].is_null(){
            file["track"]=json!({"video":v["track_video"],"stamp":v["track_stamp"],"stream":v["stream"],"format":v["format"],"convert_text":v["convert_text"]});
        }
        file
    }).collect()
}

async fn verify(plan: Arc<Plan>) -> Result<Arc<Vec<PathBuf>>> {
    let protected = Arc::new(
        services::torrents("all")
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
        verify(plan.clone()).await?;
    }
    let (reclaimable, exclusive) = space::estimate(&plan).await;
    let row = db::connection(pool).await?.transaction::<_,diesel::result::Error,_>(async |c| {
        let required=plan.roots.iter().filter(|root|plan.files.iter().any(|f|
            f.path.starts_with(root) || f.target.as_ref().is_some_and(|p|p.starts_with(root)))).collect::<Vec<_>>();
        let args=json!([id,undo,plan.files.len(),plan.action,plan.roots,intent["scope"],intent["root"],
                        intent["action"],intent["track"],intent["deleteSubscriptions"],required]);
        let row=db::batch("INSERT INTO mymedia.file_plan(library_id,undo_of,file_count,action,plan_roots,plan_scope,
                target_root,intent_action,track_number,delete_subscriptions,required_roots)
             SELECT id,$2::uuid,$3::int,$4,$5::text[],$6,$7::int,$8,$9::numeric,$10::boolean,$11::text[]
             FROM mymedia.library WHERE id=$1::uuid AND NOT retired RETURNING id::text AS data",
             args.as_array().unwrap(),&[],&[])?.get_result::<TextRow>(c).await?;
        let selected=intent["items"].as_array().into_iter().flatten().enumerate()
            .map(|(i,s)|json!([row.data,i+1,s["id"],s["revision"]])).collect::<Vec<_>>();
        db::insert(c,"INSERT INTO mymedia.plan_selection(plan_id,position,item_id,revision)",&["uuid","integer","uuid","bigint"],&selected).await?;
        let subscriptions=plan.subscriptions.iter().enumerate().map(|(i,s)|{
            let v=json!(s);
            let id=&v["identity"];
            json!([row.data,i+1,v["key"],v["label"],id["kind"],id["title"],id["ref"],id["bgm"],id["year"],id["season"]])
        }).collect::<Vec<_>>();
        db::insert(c,"INSERT INTO mymedia.plan_subscription_item(plan_id,position,key,label,kind,title,ref,bgm,year,season)",
            &["uuid","integer","text","text","text","text","text","text","text","numeric"],&subscriptions).await?;
        let paths=plan.files.iter().enumerate().map(|(i,f)|{
            let mut fields=file_values(f);
            fields.as_array_mut().unwrap().splice(0..0,[json!(row.data),json!(i+1),json!(true)]);
            fields
        }).collect::<Vec<_>>();
        db::insert(c,"INSERT INTO mymedia.plan_path(
            plan_id,position,target_present,path,target,item,stamp,
            bytes,allocated,links,destination_path,destination_device,destination_inode,track_video,
            track_stamp,stream,format,convert_text)",
            &["uuid","integer","boolean","text","text","uuid","text","numeric","numeric","numeric","text","numeric","numeric","text","text","text","text","boolean"],&paths).await?;
        sql_query(format!("SELECT p.id::text AS data FROM mymedia.file_plan p JOIN mymedia.library l ON l.id=p.library_id
                  WHERE p.id=$1::uuid AND NOT l.retired AND {ONLINE}"))
            .bind::<Text,_>(&row.data).get_result::<TextRow>(c).await
    }).await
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
    let rows=sql_query("SELECT CASE WHEN p.action='move' THEN 'move' ELSE 'delete' END AS action,
        p.plan_roots AS roots,p.plan_scope,f.path,f.target,f.item,f.stamp,f.bytes,f.allocated,f.links,f.destination_path,f.destination_device,f.destination_inode,f.track_video,f.track_stamp,f.stream,f.format,f.convert_text
        FROM mymedia.file_plan p JOIN mymedia.plan_receipt f ON f.plan_id=p.id
        JOIN mymedia.library l ON l.id=p.library_id AND NOT l.retired AND l.roots=p.plan_roots
        WHERE p.library_id=$1::uuid AND p.id=$2::uuid
        AND p.status='done' AND p.undo_of IS NULL AND p.action<>'delete'
        AND NOT EXISTS (SELECT FROM mymedia.file_plan WHERE undo_of=$2::uuid AND status IN ('done','running'))
        ORDER BY f.position")
        .bind::<Text,_>(id).bind::<Text,_>(&original).load::<ValueRow>(&mut *db::connection(pool).await?).await.map_err(offline)?;
    let first = &rows.first().ok_or_else(stale)?.data;
    let intake = first["plan_scope"] == "intake";
    let mut data = json!({"action":first["action"],"roots":first["roots"]});
    data["files"] = file_rows(rows);
    let mut plan: Plan = serde_json::from_value(data).map_err(offline)?;
    // Intake may have retired the empty delivery folder. Only a fresh undo
    // preview may establish its new anchor, never a pending confirmation.
    if plan.action == Action::Move {
        plan = tokio::task::spawn_blocking(move || {
            for f in &mut plan.files {
                if f.destination_dir.is_none()
                    || intake
                        && f.destination_dir.as_ref().is_some_and(|(p, _, _)| {
                            p.symlink_metadata()
                                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
                        })
                {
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
    let rows=sql_query("WITH page AS (
         SELECT id,updated,status,message,action,completed_count AS count,
           status='done' AND undo_of IS NULL AND action<>'delete' AND NOT EXISTS(
           SELECT FROM mymedia.file_plan u WHERE u.undo_of=p.id AND u.status IN ('done','running')) AS reversible
         FROM mymedia.file_plan p WHERE library_id=$1::uuid AND status<>'preview'
         ORDER BY updated DESC,id LIMIT 50)
         SELECT p.*,f.path,f.target FROM page p LEFT JOIN mymedia.plan_path f ON f.plan_id=p.id
         ORDER BY p.updated DESC,p.id,f.position")
        .bind::<Text,_>(id).load::<ValueRow>(c).await.map_err(offline)?;
    let mut plans: Vec<Value> = Vec::new();
    for row in rows {
        let mut v = row.data;
        let fields = v.as_object_mut().unwrap();
        let path = fields.remove("path").unwrap();
        let target = fields.remove("target").unwrap();
        if plans.last().is_none_or(|p| p["id"] != v["id"]) {
            v["files"] = json!([]);
            plans.push(v);
        }
        if !path.is_null() {
            plans.last_mut().unwrap()["files"]
                .as_array_mut()
                .unwrap()
                .push(json!({"path":path,"target":target}));
        }
    }
    Ok(Value::Array(plans))
}

pub(crate) async fn execute(pool: &db::Db, id: String, r: Confirm) -> Result<Value> {
    if !crate::infrastructure::db::uuid(&id) || !crate::infrastructure::db::uuid(&r.token) {
        return Err(stale());
    }
    let pool = pool.clone();
    tokio::spawn(async move {
        // Keep a transaction-scoped lease while the independent journal commits.
        // Losing the process releases the lease, never replays an unlink.
        let mut guard = db::connection(&pool).await?;
        (*guard)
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
    let (plan,intent,undo)=(*db::connection(pool).await?).transaction::<_,diesel::result::Error,_>(async |conn|{
      sql_query("SELECT pg_advisory_xact_lock(484917303)").execute(conn).await?;
      sql_query("SELECT id FROM mymedia.library WHERE id=$1::uuid FOR UPDATE").bind::<Text,_>(&id).execute(conn).await?;
    let mut header=sql_query(format!("UPDATE mymedia.file_plan p SET status='running',updated=now() FROM mymedia.library l
  WHERE l.id=p.library_id AND NOT l.retired AND p.id=$1::uuid AND p.library_id=$2::uuid AND p.status='preview' AND (SELECT mymedia.work_ready('file'))
  AND {ONLINE} AND l.roots=p.plan_roots
  AND p.created>now()-interval '10 minutes' AND $3=CASE WHEN action='delete' THEN '确认永久删除' ELSE '确认执行' END
  AND NOT EXISTS(SELECT FROM mymedia.scan WHERE library_id=l.id AND status='running')
  AND NOT EXISTS(SELECT FROM mymedia.file_plan u WHERE u.undo_of=p.undo_of AND u.status='done')
  RETURNING p.action,p.plan_roots,p.intent_action,p.plan_scope,p.track_number,p.delete_subscriptions,p.target_root,p.undo_of"))
      .bind::<Text,_>(&r.token).bind::<Text,_>(&id).bind::<Text,_>(r.confirm)
      .get_result::<ValueRow>(conn).await?.data;
    let rows=sql_query("SELECT path,target,item,stamp,bytes,allocated,links,destination_path,destination_device,destination_inode,track_video,track_stamp,stream,format,convert_text FROM mymedia.plan_path WHERE plan_id=$1::uuid ORDER BY position")
        .bind::<Text,_>(&r.token).load::<ValueRow>(conn).await?;
    let selection=sql_query("SELECT item_id AS id,revision FROM mymedia.plan_selection WHERE plan_id=$1::uuid ORDER BY position")
        .bind::<Text,_>(&r.token).load::<ValueRow>(conn).await?;
    // Keep the same six identity fields as acquisition::removal::identity.
    // The plan stores year and Bangumi ID as text, but the owner compares
    // integers and explicit nulls before it removes a subscription.
    let subs = sql_query("SELECT key,label,kind,title,ref,bgm::bigint AS bgm,year::bigint AS year,season
        FROM mymedia.plan_subscription_item WHERE plan_id=$1::uuid ORDER BY position")
        .bind::<Text, _>(&r.token).load::<ValueRow>(conn).await?;
    let subscriptions = subs.into_iter().map(|mut row| {
        let fields = row.data.as_object_mut().unwrap();
        let key = fields.remove("key");
        let label = fields.remove("label");
        json!({"key":key,"label":label,"identity":row.data})
    }).collect::<Vec<_>>();
    let plan=json!({"action":header["action"],"roots":header["plan_roots"],"files":file_rows(rows),"subscriptions":subscriptions});
    let intent=json!({"action":header["intent_action"],"scope":header["plan_scope"],"items":ValueRow::list(selection),
        "track":header["track_number"],"deleteSubscriptions":header["delete_subscriptions"].as_bool().unwrap_or(false),
        "root":header["target_root"].as_u64().unwrap_or(0)});
    Ok((plan,intent,header["undo_of"].take()))
   }).await.map_err(|_|stale())?;
    let outcome = run(pool, lease, &id, &r.token, plan, intent, undo).await;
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
    data: Value,
    intent: Value,
    undo: Value,
) -> Result<Value> {
    let plan: Plan = serde_json::from_value(data).map_err(offline)?;
    let undo = undo.as_str();
    let intake = undo.is_none() && intent["scope"] == "intake" && plan.action == Action::Move;
    if undo.is_none()
        && prepare(pool, id, &serde_json::from_value(intent).map_err(offline)?).await? != plan
    {
        return Err(stale());
    }
    let plan = Arc::new(plan);
    let protected = verify(plan.clone()).await?;
    if plan.action == Action::Move {
        // A missing or held catalog entry still owns its path. Reject the
        // batch before moving any sidecars, even if the file is absent.
        let occupied = sql_query(
            "SELECT EXISTS(SELECT FROM mymedia.catalog_item c
              WHERE c.library_id=$1::uuid AND NOT c.removed AND c.path=ANY($2))::text data",
        )
        .bind::<Text, _>(id)
        .bind::<Array<Text>, _>(
            plan.files
                .iter()
                .filter(|file| file.item.is_some())
                .filter_map(|file| file.target.as_ref())
                .map(|p| p.to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
        )
        .get_result::<TextRow>(&mut *db::connection(pool).await?)
        .await
        .map_err(offline)?;
        if occupied.data == "true" {
            return Err(invalid("目标路径仍有媒体条目，请先核对并重新扫描"));
        }
    }
    for f in &plan.files {
        let output = if plan.action == Action::Extract {
            let output = extraction::extract(f).await?;
            verify(plan.clone()).await?;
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
        let recorded = db::batch("WITH advanced AS (
            UPDATE mymedia.file_plan SET completed_count=completed_count+1,updated=now()
            WHERE id=$1::uuid AND status='running' AND completed_count<file_count RETURNING id,completed_count)
            INSERT INTO mymedia.plan_receipt(plan_id,position,target_present,path,target,item,stamp,bytes,allocated,links,destination_path,destination_device,destination_inode,track_video,track_stamp,stream,format,convert_text)
            SELECT id,completed_count,true,f.* FROM advanced CROSS JOIN
                (VALUES ($2::text, $3::text, $4::uuid, $5::text, $6::numeric, $7::numeric, $8::numeric, $9::text, $10::numeric, $11::numeric, $12::text, $13::text, $14::text, $15::text, $16::boolean)) f", &[json!(token)],&["text","text","uuid","text","numeric","numeric","numeric","text","numeric","numeric","text","text","text","text","boolean"],&[file_values(&result)])
            .map_err(offline)?.execute(&mut c).await.map_err(offline)?;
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
            let (old_title, new_title) =
                disk::naming::watermark_titles(&f.path, &result.path).unzip();
            let root = plan
                .roots
                .iter()
                .find(|r| result.path.starts_with(r))
                .ok_or_else(stale)?;
            (*c).transaction::<_,diesel::result::Error,_>(async |conn|{
               let fp=sql_query("SELECT fingerprint data FROM mymedia.catalog_item WHERE library_id=$1::uuid AND path=$2 AND NOT removed FOR UPDATE")
                .bind::<Text,_>(id).bind::<Text,_>(&old).get_result::<TextRow>(conn).await?.data;
               // Undoing a scanned copy/link leaves a removed row. Preserve
               // its ID and history but release its unique path transactionally.
               sql_query("WITH retired AS (
                     UPDATE mymedia.catalog_item SET path=path||'/.mymedia-removed-'||id::text,revision=revision+1
                     WHERE library_id=$1::uuid AND path=$2 AND removed RETURNING id,path
                  ) UPDATE mymedia.media_file f SET path=r.path FROM retired r,mymedia.edition e
                    WHERE e.media_id=r.id AND f.edition_id=e.id AND f.path=$2")
                .bind::<Text,_>(id).bind::<Text,_>(&new).execute(conn).await?;
               let count=sql_query(include_str!("../scanner/relocate.sql"))
                  .bind::<Text,_>(id).bind::<Text,_>(&old).bind::<Text,_>(&new).bind::<Text,_>(&fp).execute(conn).await?;
               if count!=1{return Err(diesel::result::Error::RollbackTransaction)}
               // The verified rename can change ctime. Move only tasks for that
               // exact file version, preserving pauses, cancellations and digests.
               sql_query(db::projection::render("WITH moved AS (
                  UPDATE mymedia.catalog_item SET root=$3,revision=revision+1,claim=NULL,fingerprint=$4,
                    series=CASE WHEN provider=@{private} AND series=$7 AND NOT ('series'=ANY(locked))
                                THEN $8 ELSE series END,
                    meta_tmdb_hint=coalesce(nullif($5,''),meta_tmdb_hint)
                  WHERE library_id=$1::uuid AND path=$2 RETURNING id,fingerprint
                ), identified AS (
                  UPDATE mymedia.anime_identification a SET fingerprint=m.fingerprint
                  FROM moved m WHERE a.item_id=m.id AND a.fingerprint=$6
                )
                UPDATE mymedia.subtitle_job j SET version=m.fingerprint,
                  status=CASE WHEN j.status='running' THEN 'queued' ELSE j.status END,
                  lease=NULL,updated=now()
                FROM moved m WHERE j.item_id=m.id AND j.version=$6"))
                .bind::<Text,_>(id).bind::<Text,_>(&new).bind::<Text,_>(root)
                .bind::<Text,_>(format!("{}:{}",result.stamp,fp.rsplit(':').next().unwrap_or("0")))
                .bind::<Text,_>(hint).bind::<Text,_>(&fp)
                .bind::<Nullable<Text>,_>(old_title).bind::<Nullable<Text>,_>(new_title).execute(conn).await?;
               Ok(())
            }).await.map_err(offline)?;
        }
        if f.item.is_some() && plan.action == Action::Delete {
            sql_query("UPDATE mymedia.catalog_item SET removed=true,revision=revision+1,claim=NULL,refresh_at=NULL WHERE library_id=$1::uuid AND path=$2 AND NOT removed")
         .bind::<Text,_>(id).bind::<Text,_>(f.path.to_string_lossy().into_owned()).execute(&mut c).await.map_err(offline)?;
        }
    }
    if intake {
        let delivered = plan.clone();
        tokio::task::spawn_blocking(move || disk::retire_delivery(&delivered))
            .await
            .map_err(offline)?;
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
