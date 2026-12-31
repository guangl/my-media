//! Validate legacy input once. Publish a revision only after the host commits it.
use crate::{Result, delivery, entries, merge, migration, model};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    path::{Path as FilePath, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, RwLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};
#[cfg(test)]
#[path = "../tests/unit/state/tests.rs"]
mod tests;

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

/// The host owns the database session. No credentials or connection types
/// cross the controller boundary. The old value is the published revision.
pub const PROGRESS_CHANGED: &str = "播放状态或文件已变化，稍后重新核对";
pub type Persist = dyn Fn(Option<&Value>, &Value) -> Result<()> + Send + Sync;

pub struct Acquisition {
    pub(crate) relocated: Box<Relocated>,
    #[cfg(test)]
    pub(crate) path: PathBuf,
    _lock: Option<StateLock>,
    persist: Box<Persist>,
    #[cfg(test)]
    pub(crate) token: String,
    pub(crate) preview: bool,
    pub(crate) private: bool,
    pub(crate) state: RwLock<Arc<Revision>>,
    // Only publication and the database transaction use the state writer.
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

    pub fn persistent(
        path: PathBuf,
        stored: Option<Value>,
        persist: Box<Persist>,
        relocated: impl Fn(&Value) -> Result<bool> + Send + Sync + 'static,
        offline: bool,
    ) -> Result<(Arc<Self>, mpsc::Receiver<()>)> {
        #[cfg(feature = "fixtures")]
        let preview = crate::var("MYMEDIA_TEST_GATEWAY") == "1";
        #[cfg(not(feature = "fixtures"))]
        let preview = false;
        let (mut service, rx) = Self::initialize(
            path,
            stored,
            persist,
            String::new(),
            preview,
            false,
            !offline,
        )?;
        Arc::get_mut(&mut service).unwrap().relocated = Box::new(relocated);
        Ok((service, rx))
    }

    fn initialize(
        path: PathBuf,
        stored: Option<Value>,
        persist: Box<Persist>,
        _token: String,
        preview: bool,
        private: bool,
        activate: bool,
    ) -> Result<(Arc<Self>, mpsc::Receiver<()>)> {
        let mut legacy_lock = None;
        let input = if let Some(v) = &stored {
            Some(v.clone())
        } else {
            fs::create_dir_all(path.parent().ok_or("状态文件路径无效")?)
                .map_err(|_| "状态目录不可用")?;
            let lock = File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(path.with_extension("lock"))
                .map_err(|_| "状态锁不可用")?;
            lock.try_lock().map_err(|_| "订阅服务正在运行")?;
            let guard = StateLock(lock);
            legacy_lock = Some(guard);
            match fs::read(&path) {
                Ok(data) => {
                    Some(serde_json::from_slice::<Value>(&data).map_err(|_| "订阅状态损坏")?)
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(_) => return Err("无法读取订阅状态"),
            }
        };
        let mut state = json!({"live":false,"interval":15,"shows":{},"status":{},"jobs":{},"history":{},"events":[],"seen":{},"outbox":[],"notes":{},"templates":{},"people":{}});
        if let Some(saved) = input {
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
        if stored.is_none() {
            crate::remove(&mut state, "_personalFeed");
            match fs::read(path.with_extension("anibt")) {
                Ok(bytes) => {
                    let params: Value =
                        serde_json::from_slice(&bytes).map_err(|_| "个人 RSS 无效")?;
                    state["_personalFeed"] = params;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err("无法读取个人 RSS"),
            }
        }
        let connected = state.get("_personalFeed").is_some();
        if connected
            && !(state["_personalFeed"]["key"].as_str().is_some_and(|key| {
                (1..=1024).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic())
            }) && state["_personalFeed"]["limit"]
                .as_u64()
                .is_some_and(|v| (1..=200).contains(&v)))
        {
            return Err("个人 RSS 无效");
        }
        if preview && state["live"] == true {
            return Err("不可使用生产状态作为验收副本");
        }
        let (wake, rx) = mpsc::sync_channel(1);
        if activate {
            if stored.is_some() {
                crate::quality::timeline::recover(&mut state)?;
            } else {
                crate::remove(&mut state, "_switching");
            }
            migration::restore(&mut state);
            if stored.as_ref() != Some(&state) {
                persist(stored.as_ref(), &state)?;
            }
        }
        Ok((
            Arc::new(Self {
                relocated: Box::new(|_| Ok(false)),
                #[cfg(test)]
                path,
                _lock: legacy_lock,
                persist,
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
        let current = self.revision();
        if current.data == *st {
            return Ok(());
        }
        (self.persist)(Some(&current.data), st).inspect_err(|e| {
            if *e != PROGRESS_CHANGED {
                self.shutdown()
            }
        })?;
        // Build and release large JSON trees outside the publication lock.
        let next = Arc::new(Revision::new(st.clone()));
        let previous = std::mem::replace(&mut *self.state.write().unwrap(), next);
        drop(previous);
        Ok(())
    }
}
