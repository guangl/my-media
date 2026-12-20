use crate::{System, db, library};
use diesel::sql_types::{Array, Text};
use diesel::{QueryableByName, sql_query};
use diesel_async::RunQueryDsl;
use notify::{RecursiveMode, Watcher};
use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

// Recursive watch registration can report unreadable children at every startup.
// This is not an event queue overflow. Real changes and periodic scans still run.
pub(super) fn permission_failure(error: &notify::Error) -> bool {
    matches!(&error.kind, notify::ErrorKind::Io(e) if e.kind() == ErrorKind::PermissionDenied)
}

pub async fn monitor(system: Arc<System>) {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<PathBuf>(4096);
    let overflow = Arc::new(AtomicBool::new(false));
    let flag = overflow.clone();
    let mut watcher =
        notify::recommended_watcher(move |event: notify::Result<notify::Event>| match event {
            Ok(e) if !e.need_rescan() => {
                if !e.kind.is_access() {
                    for path in e.paths {
                        if tx.try_send(path).is_err() {
                            flag.store(true, Relaxed)
                        }
                    }
                }
            }
            Err(error) if permission_failure(&error) => {
                tracing::warn!("媒体子目录无读取权限，部分文件变化无法监听");
            }
            _ => flag.store(true, Relaxed),
        })
        .ok();
    let mut watching = HashSet::new();
    let mut pending = HashSet::new();
    let mut interval = tokio::time::interval(Duration::from_secs(2));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        let Ok(pool) = system.ready().await else {
            continue;
        };
        let Ok(mut c) = db::connection(pool).await else {
            continue;
        };
        let Ok(roots) = sql_query(
            "SELECT id::text,roots FROM mymedia.library WHERE NOT retired AND (rules='{}' OR rules->>'watch'='true')",
        )
        .load::<Watched>(&mut c)
        .await
        else {
            continue;
        };
        drop(c);
        let mut events = HashSet::new();
        while events.len() < 4096
            && let Ok(path) = rx.try_recv()
        {
            events.insert(path);
        }
        let all = overflow.swap(false, Relaxed);
        let mut valid = HashSet::new();
        for row in roots {
            for dir in row.roots {
                let p = PathBuf::from(&dir);
                if all || events.iter().any(|v| v.starts_with(&p)) {
                    pending.insert(row.id.clone());
                }
                if !p.is_dir() {
                    continue;
                }
                valid.insert(p.clone());
                if !watching.contains(&p)
                    && library::check_root(&dir).is_some()
                    && let Some(w) = &mut watcher
                    && w.watch(&p, RecursiveMode::Recursive).is_ok()
                {
                    watching.insert(p);
                }
            }
        }
        for old in watching.difference(&valid) {
            if let Some(w) = &mut watcher {
                let _ = w.unwatch(old);
            }
        }
        watching.retain(|p| valid.contains(p));
        let Ok(mut c) = db::connection(pool).await else {
            continue;
        };
        // Repeated notifications must not postpone a pending scan indefinitely.
        if !pending.is_empty() && sql_query("UPDATE mymedia.library SET dirty_at=LEAST(dirty_at,now()+interval '2 seconds') WHERE id::text=ANY($1)")
            .bind::<Array<Text>,_>(pending.iter().collect::<Vec<_>>()).execute(&mut c).await.is_ok(){pending.clear()}
        let n=sql_query("WITH due AS (
           SELECT id,CASE WHEN dirty_at IS NOT NULL THEN 'event' ELSE 'reconcile' END AS cause FROM mymedia.library
           WHERE NOT retired AND NOT (roots <@ unavailable) AND (dirty_at<=now() OR reconcile_at<=now()) FOR UPDATE SKIP LOCKED
         ), added AS (
           INSERT INTO mymedia.scan(library_id,trigger_kind) SELECT id,cause FROM due ON CONFLICT DO NOTHING RETURNING library_id
         ) UPDATE mymedia.library SET dirty_at=NULL,reconcile_at=now()+interval '6 hours' WHERE id IN (SELECT library_id FROM added)").execute(&mut c).await;
        if matches!(n, Ok(1..)) {
            system.wake.notify_one()
        }
    }
}

#[derive(QueryableByName)]
struct Watched {
    #[diesel(sql_type=Text)]
    id: String,
    #[diesel(sql_type=Array<Text>)]
    roots: Vec<String>,
}
