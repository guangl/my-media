use super::{Engine, Error, batch, state};
use crate::infrastructure::db;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use tempfile::NamedTempFile;

pub(crate) static PROGRESS: AtomicU64 = AtomicU64::new(0);
pub(crate) static COMPLETED: AtomicU64 = AtomicU64::new(0);

// Keep two fixed slots per database. Only the inactive slot may be reset.
// The lock also protects the gap between reading the pointer and opening Tantivy.
pub(super) struct Slots {
    root: PathBuf,
    second: bool,
    _lock: File,
}

impl Slots {
    pub fn open(origin: &str) -> Result<(Self, Engine), Error> {
        let root = db::data().join("indexes/search-v3").join(origin);
        std::fs::create_dir_all(root.parent().unwrap())?;
        let lock = OpenOptions::new()
            .create(true)
            .append(true)
            .open(root.with_extension("lock"))?;
        lock.try_lock()?;
        let second = match std::fs::read_to_string(root.with_extension("active")) {
            Ok(text) if text == "b" => true,
            Ok(text) if text == "a" => false,
            Err(e) if e.kind() == ErrorKind::NotFound => false,
            _ => return Err("invalid search index pointer".into()),
        };
        let slots = Self {
            root,
            second,
            _lock: lock,
        };
        let engine = Engine::open(&slots.path(second))?;
        Ok((slots, engine))
    }

    fn path(&self, second: bool) -> PathBuf {
        if second {
            self.root.with_extension("b")
        } else {
            self.root.clone()
        }
    }

    async fn requested(&self) -> bool {
        tokio::fs::symlink_metadata(self.root.with_extension("rebuild"))
            .await
            .is_ok_and(|m| m.is_file())
    }

    async fn begin(&self) -> Result<Engine, Error> {
        let path = self.path(!self.second);
        let fresh = tokio::task::spawn_blocking(move || Engine::reset(&path)).await??;
        tokio::fs::remove_file(self.root.with_extension("rebuild")).await?;
        Ok(fresh)
    }

    async fn activate(&mut self) -> Result<(), Error> {
        let pointer = self.root.with_extension("active");
        let second = !self.second;
        tokio::task::spawn_blocking(move || -> Result<(), Error> {
            let mut temp = NamedTempFile::new_in(pointer.parent().unwrap())?;
            temp.write_all(if second { b"b" } else { b"a" })?;
            temp.as_file().sync_all()?;
            temp.persist(pointer)?;
            Ok(())
        })
        .await??;
        self.second = second;
        COMPLETED.fetch_add(1, Relaxed);
        Ok(())
    }

    // Advance the replacement by at most one batch per live index iteration.
    // A failed replacement leaves the working reader and its pointer untouched.
    pub async fn advance(
        &mut self,
        pool: &db::Db,
        live: &mut Engine,
        pending: &mut Option<Engine>,
    ) -> Result<(), Error> {
        let mut next = if let Some(engine) = pending.take() {
            engine
        } else if self.requested().await {
            self.begin().await?
        } else {
            return Ok(());
        };
        let changes = batch(pool, next.cursor).await?;
        if !changes.is_empty() {
            next = tokio::task::spawn_blocking(move || next.apply(changes)).await??;
        }
        if next.cursor >= live.cursor && next.cursor == state(pool).await?.watermark {
            self.activate().await?;
            *live = next;
            PROGRESS.store(0, Relaxed);
        } else {
            PROGRESS.store(next.cursor as u64, Relaxed);
            *pending = Some(next);
        }
        Ok(())
    }
}
