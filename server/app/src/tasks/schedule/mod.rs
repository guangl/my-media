use crate::infrastructure::db::{PooledConn, Result, invalid, offline};
use crate::library::cron::next;
use crate::mymedia::v1::UpdateLibraryRequest;
use crate::{infrastructure::db, infrastructure::db::Database, library};
use diesel::sql_query;
use diesel::sql_types::{Array, Bool, Text};
use diesel_async::RunQueryDsl;

use std::sync::Arc;
use std::time::Duration;

pub async fn update(mut c: PooledConn, r: UpdateLibraryRequest) -> Result<()> {
    let cron = r.cron.trim();
    let when = next(cron)?;
    let naming = r.naming.trim();
    crate::ingestion::files::validate_template(naming)?;
    let n=sql_query("UPDATE mymedia.library SET cron=$2,next_scan=NULLIF($3,'')::timestamptz,naming=$4,idle_only=$5 WHERE id=$1::uuid AND NOT retired")
    .bind::<Text,_>(r.id).bind::<Text,_>(cron).bind::<Text,_>(when).bind::<Text,_>(naming).bind::<Bool,_>(r.idle_only).execute(&mut c).await.map_err(offline)?;
    if n != 1 {
        return Err(invalid("媒体库不存在"));
    }
    Ok(())
}

#[derive(diesel::QueryableByName)]
struct Due {
    #[diesel(sql_type=Text)]
    id: String,
    #[diesel(sql_type=Text)]
    cron: String,
}

async fn tick(wake: &tokio::sync::Notify, pool: &db::Db, check: bool) -> Result<()> {
    if check {
        crate::ingestion::files::recover(pool).await?;
        crate::monitoring::metrics::events::trim(&mut *db::connection(pool).await?).await?;
    }
    let windows = sql_query("SELECT kind AS id, cron FROM mymedia.work_limit WHERE due<=now()")
        .load::<Due>(&mut *db::connection(pool).await?)
        .await
        .map_err(offline)?;
    for window in windows {
        let following = next(&window.cron)?;
        sql_query("UPDATE mymedia.work_limit SET opened_until=due+make_interval(mins=>minutes),due=$3::timestamptz
          WHERE kind=$1 AND cron=$2 AND due<=now()")
          .bind::<Text,_>(window.id).bind::<Text,_>(window.cron).bind::<Text,_>(following)
          .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    }
    let due = sql_query("SELECT id::text,cron FROM mymedia.library WHERE next_scan<=now() AND NOT (roots <@ unavailable)")
        .load::<Due>(&mut *db::connection(pool).await?)
        .await
        .map_err(offline)?;
    for l in due {
        let when = next(&l.cron)?;
        let mut c = db::connection(pool).await?;
        sql_query("WITH due AS (
                UPDATE mymedia.library SET next_scan=$3::timestamptz WHERE id=$1::uuid AND cron=$2 AND next_scan<=now() RETURNING id
            ) INSERT INTO mymedia.scan(library_id,trigger_kind) SELECT id,'cron' FROM due ON CONFLICT DO NOTHING")
            .bind::<Text,_>(&l.id).bind::<Text,_>(&l.cron).bind::<Text,_>(when).execute(&mut c).await.map_err(offline)?;
    }
    if !check {
        return Ok(());
    }
    let libraries = library::list(db::connection(pool).await?).await?;
    for l in libraries {
        let roots = l.roots.clone();
        let unavailable = tokio::task::spawn_blocking(move || {
            roots
                .into_iter()
                .filter(|p| library::check_root(p).is_none())
                .collect::<Vec<_>>()
        })
        .await
        .map_err(offline)?;
        if unavailable == l.unavailable {
            continue;
        }
        let mut c = db::connection(pool).await?;
        // A single root can return while sibling mounts remain offline.
        // An active scan may already have passed that root, so retain a
        // pending reconciliation when it cannot accept a new task.
        let added = sql_query("WITH changed AS (
            UPDATE mymedia.library l SET unavailable=$2,
              dirty_at=CASE WHEN $3::text[] <@ $2::text[] THEN dirty_at WHEN EXISTS(
                SELECT FROM mymedia.scan s WHERE s.library_id=l.id AND (s.status='running'
                  OR (s.status IN ('queued','paused') AND s.completed_roots>0))
              ) THEN now() ELSE NULL END
            WHERE id=$1::uuid AND unavailable=$3 AND roots=$4 AND NOT retired RETURNING id
        ) INSERT INTO mymedia.scan(library_id,trigger_kind)
        SELECT id,'recovery' FROM changed WHERE NOT ($3 <@ $2) AND
          COALESCE((SELECT status FROM mymedia.scan WHERE library_id=changed.id ORDER BY created_at DESC LIMIT 1),'') <> 'cancelled'
        ON CONFLICT DO NOTHING")
        .bind::<Text,_>(l.id).bind::<Array<Text>,_>(unavailable).bind::<Array<Text>,_>(l.unavailable).bind::<Array<Text>,_>(l.roots).execute(&mut c).await.map_err(offline)?;
        if added > 0 {
            wake.notify_one();
        }
    }
    Ok(())
}

pub async fn monitor(database: Arc<Database>, wake: Arc<tokio::sync::Notify>) {
    let mut passes = 0;
    loop {
        if let Ok(pool) = database.ready().await {
            if tick(&wake, pool, passes % 3 == 0).await.is_err() {
                tracing::warn!("schedule check failed");
            }
            if passes == 0
                && let Ok(mut c) = db::connection(pool).await
                && let Ok(s) = db::settings(&mut c).await
            {
                drop(c);
                if crate::infrastructure::cache::trim(s.cache_gib)
                    .await
                    .is_err()
                {
                    tracing::warn!("cache maintenance failed");
                }
            }
            passes = (passes + 1) % 6;
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
}

#[cfg(test)]
#[path = "../../../../tests/app/tasks/schedule/tests.rs"]
mod tests;
