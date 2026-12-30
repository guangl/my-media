//! Exclusive file lock, version migration and atomic publication of acquisition state.
use crate::{Result, delivery, entries, merge, migration, model};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::Write,
    path::{Path as FilePath, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, RwLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};
use tempfile::NamedTempFile;

pub(crate) fn write_json(path: &FilePath, v: &Value) -> Result<()> {
    let write = || -> std::io::Result<()> {
        let mut tmp = NamedTempFile::new_in(path.parent().unwrap())?;
        serde_json::to_writer(&mut tmp, v)?;
        tmp.flush()?;
        tmp.as_file().sync_all()?;
        tmp.persist(path)?;
        Ok(())
    };
    write().map_err(|_| "无法保存订阅状态")
}

// Explicit unlock also releases a descriptor briefly inherited by a child
// process between fork and exec, including on a failed state load.
struct StateLock(File);
impl Drop for StateLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub(crate) type Relocated = dyn Fn(&Value) -> Result<bool> + Send + Sync;
// Each committed revision owns its own immutable receipt index. Most
// revisions are never scanned, so build it only on first use.
#[cfg_attr(test, derive(Clone))]
pub(crate) struct Revision {
    pub(crate) data: Value,
    deliveries: OnceLock<Arc<DeliveryIndex>>,
}

impl Revision {
    fn new(data: Value) -> Self {
        Self {
            data,
            deliveries: OnceLock::new(),
        }
    }
}

pub struct DeliveryIndex(HashSet<String>);

impl DeliveryIndex {
    pub fn contains(&self, root: &str, path: &str, version: &str) -> bool {
        let Some(key) = subscription_core::path_key(version) else {
            return false;
        };
        let Some(relative) = FilePath::new(path)
            .strip_prefix(root)
            .ok()
            .and_then(FilePath::to_str)
        else {
            return false;
        };
        self.0.contains(&format!("{key}:{relative}"))
    }
}

pub struct Acquisition {
    pub(crate) relocated: Box<Relocated>,
    pub(crate) path: PathBuf,
    _lock: StateLock,
    #[cfg(test)]
    pub(crate) token: String,
    pub(crate) preview: bool,
    pub(crate) private: bool,
    pub(crate) state: RwLock<Arc<Revision>>,
    // Only publication and the final atomic file swap use the state writer.
    // Neither the subscription lane nor the quality lane owns review slots.
    pub(crate) writer: Mutex<()>,
    pub(crate) subscriptions: Mutex<()>,
    pub(crate) transfers: Mutex<()>,
    pub(crate) wake: mpsc::SyncSender<()>,
    pub(crate) stopping: AtomicBool,
    pub(crate) archive: Mutex<Option<delivery::Work>>,
    pub(crate) personal: Mutex<Value>,
    pub(crate) calendar: Mutex<(i64, Vec<Value>)>,
    pub(crate) choices: Mutex<Value>,
    pub(crate) quality_ready: Mutex<BTreeMap<String, Vec<Value>>>,
    pub(crate) quality_feeds: Mutex<BTreeMap<i64, Arc<crate::quality::FeedCache>>>,
    pub(crate) downloader: Mutex<(i64, Value)>,
}

impl Acquisition {
    /// The host owns the exclusive state lock and drives each phase itself.
    pub fn hosted(
        path: PathBuf,
        relocated: impl Fn(&Value) -> Result<bool> + Send + Sync + 'static,
    ) -> Result<(Arc<Self>, mpsc::Receiver<()>)> {
        #[cfg(feature = "fixtures")]
        let preview = crate::var("MYMEDIA_TEST_GATEWAY") == "1";
        #[cfg(not(feature = "fixtures"))]
        let preview = false;
        let (mut service, rx) = Self::open(path, String::new(), preview, false)?;
        let engine = Arc::get_mut(&mut service).unwrap();
        engine.relocated = Box::new(relocated);
        let mut state = engine.read();
        if migration::restore(&mut state) {
            engine.commit(&state)?;
        }
        Ok((service, rx))
    }

    /// Offline ANI-RSS import uses the same exclusive lock as the main server.
    /// Never reconcile or rewrite an existing library during a dry run.
    pub fn for_cutover(path: PathBuf) -> Result<Arc<Self>> {
        if !path.is_absolute() {
            return Err("需要主服务订阅状态文件的绝对路径");
        }
        Ok(Self::open(path, String::new(), false, false)?.0)
    }

    pub fn saved_details(&self, show: &Value) -> Option<Value> {
        let revision = self.state.read().ok()?.clone();
        let state = &revision.data;
        let identity = subscription_core::identity(show);
        let (key, _) = entries(&state["shows"])
            .find(|(_, v)| v["kind"] != "av" && subscription_core::identity(v) == identity)?;
        state["_metadata"].get(key).cloned()
    }

    pub fn shutdown(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        let _ = self.wake.try_send(());
    }

    pub(crate) fn open(
        path: PathBuf,
        _token: String,
        preview: bool,
        private: bool,
    ) -> Result<(Arc<Self>, mpsc::Receiver<()>)> {
        fs::create_dir_all(path.parent().ok_or("状态文件路径无效")?)
            .map_err(|_| "状态目录不可用")?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("lock"))
            .map_err(|_| "状态锁不可用")?;
        lock.try_lock().map_err(|_| "订阅服务正在运行")?;
        let lock = StateLock(lock);
        let mut state = json!({"live":false,"interval":15,"shows":{},"status":{},"jobs":{},"history":{},"events":[],"seen":{},"outbox":[],"notes":{},"templates":{},"people":{}});
        match fs::read(&path) {
            Ok(data) => {
                let saved: Value = serde_json::from_slice(&data).map_err(|_| "订阅状态损坏")?;
                if !saved["shows"].is_object() || !saved["live"].is_boolean() {
                    return Err("订阅状态无效");
                }
                merge(&mut state, saved);
                for k in [
                    "shows",
                    "status",
                    "jobs",
                    "history",
                    "people",
                    "templates",
                    "seen",
                    "notes",
                ] {
                    if !state[k].is_object() {
                        return Err("订阅状态无效");
                    }
                }
                if !state["events"].is_array() || !state["outbox"].is_array() {
                    return Err("订阅记录无效");
                }
                migration::park(&mut state)?;
                for (key, show) in state["shows"].as_object_mut().unwrap() {
                    if show["kind"] == "anime" {
                        model::normalize_feeds(show)?;
                    }
                    migration::validate(key, show)?;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err("无法读取订阅状态"),
        }
        if preview && state["live"] == true {
            return Err("不可使用生产状态作为验收副本");
        }
        let (wake, rx) = mpsc::sync_channel(1);
        let connected = path.with_extension("anibt").is_file();
        Ok((
            Arc::new(Self {
                relocated: Box::new(|_| Ok(false)),
                path,
                _lock: lock,
                #[cfg(test)]
                token: _token,
                preview,
                private,
                state: RwLock::new(Arc::new(Revision::new(state))),
                writer: Mutex::new(()),
                subscriptions: Mutex::new(()),
                transfers: Mutex::new(()),
                wake,
                stopping: AtomicBool::new(false),
                archive: Mutex::new(None),
                personal: Mutex::new(json!({"connected":connected})),
                calendar: Mutex::new((0, Vec::new())),
                choices: Mutex::new(json!({})),
                quality_ready: Mutex::default(),
                quality_feeds: Mutex::default(),
                downloader: Mutex::new((0, Value::Null)),
            }),
            rx,
        ))
    }
    pub fn stopping(&self) -> bool {
        self.stopping.load(Ordering::Relaxed)
    }
    pub(crate) fn revision(&self) -> Arc<Revision> {
        self.state.read().unwrap().clone()
    }
    pub(crate) fn read(&self) -> Value {
        self.revision().data.clone()
    }
    /// A writer can have published the file but not yet committed its
    /// receipt. In that case the caller must defer movement and retry.
    pub fn organized_paths(&self) -> Option<Arc<DeliveryIndex>> {
        let subscriptions = self.subscriptions.try_lock().ok()?;
        let guard = self.writer.try_lock().ok()?;
        let revision = self.revision();
        drop(guard);
        drop(subscriptions);
        let index = revision.deliveries.get_or_init(|| {
            let mut paths = HashSet::new();
            for (_, history) in entries(&revision.data["history"]) {
                for (_, item) in entries(history) {
                    let Some(relative) = item["_organized"].as_str() else {
                        continue;
                    };
                    let Some(key) = subscription_core::history_key(&item["identity"]) else {
                        continue;
                    };
                    paths.insert(format!("{key}:{relative}"));
                }
            }
            Arc::new(DeliveryIndex(paths))
        });
        Some(index.clone())
    }

    // Subscription commands are serialized with each other. Their snapshots
    // can span network requests and copies, so never publish the old review
    // queues, upgrade jobs or replacement records alongside their own edits.
    pub(crate) fn save_subscriptions(&self, st: &Value) -> Result<()> {
        self.save_receipt(st, None)
    }

    pub(crate) fn save_receipt(&self, st: &Value, receipt: Option<&str>) -> Result<()> {
        let _writer = self.writer.lock().map_err(|_| "订阅写入不可用")?;
        let current = self.revision();
        let latest = &current.data;
        for (id, job) in entries(&st["jobs"]) {
            let previous = &latest["jobs"][id];
            for (old, new) in [
                (previous, job),
                (&previous["_swap"]["next"], &job["_swap"]["next"]),
            ] {
                if new["_expected"] != old["_expected"]
                    && crate::downloads::collides(&latest["_upgrades"], new)
                {
                    return Err(crate::downloads::DUPLICATE);
                }
            }
        }
        let mut next = st.clone();
        for name in ["_upgrades", "_quality", "_revisions"] {
            if let Some(value) = latest.get(name) {
                next[name] = value.clone();
            } else {
                crate::remove(&mut next, name);
            }
        }
        // Only this lane consumes cleanup records. A completed subscription
        // can also enqueue a new receipt while a quality check is running.
        for (tag, value) in entries(&st["_quality"]["cleanup"]) {
            if value["delivery"] == true && latest["_quality"]["cleanup"][tag].is_null() {
                next["_quality"]["cleanup"][tag] = value.clone();
            }
        }
        if let Some(tag) = receipt {
            if let Some(value) = st["_quality"]["cleanup"].get(tag) {
                next["_quality"]["cleanup"][tag] = value.clone();
            } else if next["_quality"].is_object() {
                crate::remove(&mut next["_quality"]["cleanup"], tag);
            }
        }
        if next != *latest {
            self.commit(&next)?;
        }
        Ok(())
    }

    // Called only by a serialized writer. Publish after durable replacement.
    pub(crate) fn commit(&self, st: &Value) -> Result<()> {
        write_json(&self.path, st)?;
        // Build and release large JSON trees outside the publication lock.
        let next = Arc::new(Revision::new(st.clone()));
        let previous = std::mem::replace(&mut *self.state.write().unwrap(), next);
        drop(previous);
        Ok(())
    }
}
