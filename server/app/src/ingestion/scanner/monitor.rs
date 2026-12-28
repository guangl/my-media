use crate::media::captions::managed_root;
use crate::{
    infrastructure::db, infrastructure::db::Database, infrastructure::db::uuid,
    infrastructure::telemetry::STARTED, library,
};
use diesel::sql_types::{Array, Bool, Text};
use diesel::{QueryableByName, sql_query};
use diesel_async::RunQueryDsl;
use notify::{Config, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashSet;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

// Recursive watch registration can report unreadable children at every startup.
// This is not an event queue overflow. Real changes and periodic scans still run.
pub(super) fn permission_failure(error: &notify::Error) -> bool {
    matches!(&error.kind, notify::ErrorKind::Io(e) if e.kind() == ErrorKind::PermissionDenied)
}

// A directory creation can be the only event when a populated folder is
// moved into sub. Removed paths must work without a filesystem lookup too.
pub(super) fn managed_id<'a>(root: &Path, event: &'a Path) -> Option<&'a str> {
    let id = event.strip_prefix(root).ok()?.iter().next()?.to_str()?;
    uuid(id).then_some(id)
}

pub async fn monitor(database: Arc<Database>, wake: Arc<tokio::sync::Notify>) {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<PathBuf>(4096);
    // A hard link created outside a watched root can change the catalogue
    // file's ctime without raising a notification inside that root.
    let _ = database.wake.file_changes.set(tx.clone());
    let overflow = Arc::new(AtomicBool::new(false));
    let flag = overflow.clone();
    let mut watcher = RecommendedWatcher::new(
        move |event: notify::Result<notify::Event>| match event {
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
        },
        Config::default().with_follow_symlinks(false),
    )
    .ok();
    let started = STARTED.to_rfc3339();
    let mut startup = true;
    let mut roots = Vec::new();
    let mut refresh = tokio::time::Instant::now();
    let mut watching = HashSet::new();
    let mut pending = HashSet::new();
    let mut pending_files = HashSet::<String>::new();
    let mut managed_watch = None;
    let mut interval = tokio::time::interval(Duration::from_secs(2));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = interval.tick() => (),
            _ = database.wake.roots.notified() => refresh = tokio::time::Instant::now(),
        }
        let Ok(pool) = database.ready().await else {
            continue;
        };
        if tokio::time::Instant::now() >= refresh {
            let Ok(mut c) = db::connection(pool).await else {
                continue;
            };
            let Ok(updated) = sql_query(
                "SELECT id::text,roots,created_at < $1::text::timestamptz AS preexisting
                 FROM mymedia.library WHERE NOT retired AND watch",
            )
            .bind::<Text, _>(&started)
            .load::<Watched>(&mut c)
            .await
            else {
                continue;
            };
            roots = updated;
            refresh = tokio::time::Instant::now() + Duration::from_secs(20);
        }
        let mut events = HashSet::new();
        while events.len() < 4096
            && let Ok(path) = rx.try_recv()
        {
            events.insert(path);
        }
        let mut all = overflow.swap(false, Relaxed);
        // Watch only active subtitles, never the database configuration, caches or images.
        let current = managed_root(false)
            .or_else(|| managed_root(true))
            .and_then(|root| {
                let meta = root.symlink_metadata().ok()?;
                meta.is_dir().then_some((root, meta.dev(), meta.ino()))
            });
        if current != managed_watch {
            if let Some((old, _, _)) = managed_watch.take() {
                if let Some(w) = &mut watcher {
                    let _ = w.unwatch(&old);
                }
                // A replaced root can lose delete events for its old children.
                all = true;
            }
            if let Some((root, dev, ino)) = current
                && let Some(w) = &mut watcher
                && w.watch(&root, RecursiveMode::Recursive).is_ok()
            {
                managed_watch = Some((root, dev, ino));
            }
        }
        if let Some((root, _, _)) = &managed_watch {
            pending_files.extend(
                events
                    .iter()
                    .filter_map(|path| managed_id(root, path).map(str::to_owned)),
            );
        }
        let mut valid = HashSet::new();
        for row in &roots {
            for dir in &row.roots {
                let p = PathBuf::from(dir);
                if all || events.iter().any(|v| v.starts_with(&p)) {
                    pending.insert(row.id.clone());
                }
                if !p.is_dir() {
                    continue;
                }
                valid.insert(p.clone());
                if !watching.contains(&p)
                    && library::check_root(dir).is_some()
                    && let Some(w) = &mut watcher
                    && w.watch(&p, RecursiveMode::Recursive).is_ok()
                {
                    // HTTP can be ready before the first watch. Check after registration
                    // to catch arrivals in that gap without rescanning unchanged roots.
                    // New libraries already enqueue their initial scan on creation.
                    if startup
                        && row.preexisting
                        && p.metadata().is_ok_and(|m| m.mtime() >= STARTED.timestamp())
                    {
                        pending.insert(row.id.clone());
                    }
                    watching.insert(p);
                }
            }
        }
        startup = false;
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
        if (!pending.is_empty() || !pending_files.is_empty())
            && sql_query(
                "UPDATE mymedia.library SET dirty_at=LEAST(dirty_at,now()+interval '2 seconds')
             WHERE NOT retired AND watch
             AND (id::text=ANY($1) OR id IN (
                SELECT c.library_id FROM mymedia.media_file f
                JOIN mymedia.edition e ON e.id=f.edition_id
                JOIN mymedia.catalog_item c ON c.id=e.media_id
                WHERE f.id=ANY($2::text[]::uuid[]) AND NOT c.removed))",
            )
            .bind::<Array<Text>, _>(pending.iter().collect::<Vec<_>>())
            .bind::<Array<Text>, _>(pending_files.iter().collect::<Vec<_>>())
            .execute(&mut c)
            .await
            .is_ok()
        {
            pending.clear();
            pending_files.clear();
        }
        let n=sql_query("WITH due AS (
           SELECT id,CASE WHEN dirty_at IS NOT NULL THEN 'event' ELSE 'reconcile' END AS cause FROM mymedia.library
           WHERE NOT retired AND NOT (roots <@ unavailable) AND (dirty_at<=now() OR reconcile_at<=now()) FOR UPDATE SKIP LOCKED
         ), added AS (
           INSERT INTO mymedia.scan(library_id,trigger_kind) SELECT id,cause FROM due ON CONFLICT DO NOTHING RETURNING library_id
         ) UPDATE mymedia.library SET dirty_at=NULL,reconcile_at=now()+interval '6 hours' WHERE id IN (SELECT library_id FROM added)").execute(&mut c).await;
        if matches!(n, Ok(1..)) {
            wake.notify_one()
        }
    }
}

#[derive(QueryableByName)]
struct Watched {
    #[diesel(sql_type=Text)]
    id: String,
    #[diesel(sql_type=Array<Text>)]
    roots: Vec<String>,
    #[diesel(sql_type=Bool)]
    preexisting: bool,
}
