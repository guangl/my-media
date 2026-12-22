use super::{Confirm, Intent, execute, preview};
use crate::{System, db, viewing::Data};
use diesel::{
    OptionalExtension, sql_query,
    sql_types::{Bool, Text},
};
use diesel_async::RunQueryDsl;
use std::{sync::Arc, time::Duration};

pub(crate) fn auto_import() -> bool {
    std::env::var("MYMEDIA_AUTO_IMPORT").as_deref() == Ok("1")
}

async fn tick(pool: &db::Db) -> db::Result<()> {
    let row=sql_query("WITH candidate AS (
 SELECT c.id,c.fingerprint,c.revision,c.library_id,r.action,array_position(l.roots,r.target)-1 dest,r.since
 FROM (SELECT library_id,source,target,action,since FROM mymedia.organize_rule
 UNION ALL SELECT id,base,base,'move','epoch'::timestamptz FROM mymedia.library lib CROSS JOIN LATERAL unnest(lib.roots) base
 WHERE $1 AND lib.kind='movie' AND base LIKE '%/.private-video'
 AND NOT EXISTS(SELECT FROM mymedia.organize_rule WHERE library_id=lib.id)) r JOIN mymedia.library l ON l.id=r.library_id JOIN mymedia.catalog c ON c.library_id=l.id AND c.root=r.source
 LEFT JOIN mymedia.organize_attempt a ON a.item_id=c.id AND a.fingerprint=c.fingerprint
 WHERE NOT l.retired AND NOT c.removed AND NOT c.held AND c.problem='' AND c.missing_since IS NULL
 AND (r.action<>'move' OR (l.naming NOT LIKE '{flat}%' AND c.provider='av' AND c.path=c.root||'/'||regexp_replace(c.path,'^.*/','')))
 AND c.added_at>r.since AND c.added_at<now()-interval '2 minutes' AND c.note='已采集' AND c.claim IS NULL
 AND c.refresh_hold IS NULL AND r.source=ANY(l.roots) AND r.target=ANY(l.roots) AND cardinality(l.unavailable)=0
 AND (a.item_id IS NULL OR (a.result='等待复查' AND a.updated<now()-interval '30 minutes'))
 AND NOT EXISTS(SELECT FROM mymedia.scan WHERE library_id=l.id AND status='running')
 AND mymedia.in_window('file') AND mymedia.work_ready('file') ORDER BY c.added_at LIMIT 1 FOR UPDATE OF c SKIP LOCKED),
 reserved AS (INSERT INTO mymedia.organize_attempt(item_id,fingerprint,result) SELECT id,fingerprint,'等待复查' FROM candidate
 ON CONFLICT(item_id,fingerprint) DO UPDATE SET updated=now() RETURNING *)
 SELECT json_build_array(c.library_id,c.id,c.fingerprint,c.since,json_build_object('action',action,'scope',CASE WHEN action='move' THEN 'private' ELSE 'version' END,'root',dest,
 'items',json_build_array(json_build_object('id',id,'revision',revision))))::text data FROM candidate c JOIN reserved a ON c.id=a.item_id")
 .bind::<Bool,_>(auto_import()).get_result::<Data>(&mut db::connection(pool).await?).await.optional().map_err(db::offline)?;
    let Some(row) = row else { return Ok(()) };
    let (lib, id, fp, since, intent): (String, String, String, String, Intent) =
        serde_json::from_str(&row.data).map_err(db::offline)?;
    let plan = match preview(pool, &lib, intent).await {
        Ok(p) => p,
        Err(_) => return Ok(()),
    };
    let token = plan["token"].as_str().ok_or_else(super::stale)?.to_owned();
    let n=sql_query("UPDATE mymedia.organize_attempt SET result='执行中',updated=now() WHERE item_id=$1::uuid AND fingerprint=$2
 AND EXISTS(SELECT FROM mymedia.file_plan p JOIN mymedia.library l ON p.library_id=l.id
 LEFT JOIN mymedia.organize_rule r ON r.library_id=l.id
 WHERE p.id=$3::uuid AND p.manifest->'roots'=to_jsonb(l.roots)
 AND ((p.intent->>'scope'='private' AND r.library_id IS NULL)
 OR (r.since=$4::timestamptz AND r.target=l.roots[(p.intent->>'root')::int+1])))")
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

pub(crate) async fn monitor(system: Arc<System>) {
    loop {
        tokio::time::sleep(Duration::from_secs(30)).await;
        if let Ok(pool) = system.ready().await
            && tick(pool).await.is_err()
        {
            tracing::warn!("automatic organization unavailable");
        }
    }
}
