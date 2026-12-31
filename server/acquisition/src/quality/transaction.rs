//! Network, probing and staging run on a private snapshot. Rebase only the
//! current transfer's edits before a durable checkpoint. Queue reductions,
//! history and counters are always calculated on the latest state.
use super::dispatch;
use crate::{Acquisition, Result, downloads, entries, remove, s, state::Revision};
use serde_json::Value;
use std::sync::{Arc, MutexGuard};

const LOCKED: &str = "订阅写入不可用";
pub(super) const STALE: &str = "任务已变化或调度已暂停，请刷新后重试";

pub(super) struct Work<'a> {
    pub(super) owner: &'a Acquisition,
    base: Arc<Revision>,
    key: &'a str,
    writer: Option<MutexGuard<'a, ()>>,
    library: Option<MutexGuard<'a, ()>>,
    #[cfg(test)]
    detached: bool,
}

impl<'a> Work<'a> {
    fn new(owner: &'a Acquisition, key: &'a str) -> Self {
        Self {
            owner,
            key,
            base: owner.revision(),
            writer: None,
            library: None,
            #[cfg(test)]
            detached: false,
        }
    }

    // Unit fixtures can supply an isolated, unpublished state directly.
    #[cfg(test)]
    pub(super) fn fixture(owner: &'a Acquisition) -> Self {
        Self {
            detached: true,
            ..Self::new(owner, "")
        }
    }

    // Called after staging, never while copying a backup or running FFmpeg.
    // The subscription lane also updates history during ordinary delivery.
    pub(super) fn install(
        &mut self,
        st: &mut Value,
        verify: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        self.library = Some(self.owner.subscriptions.lock().map_err(|_| LOCKED)?);
        verify()?;
        self.seal(st)?;
        if self.owner.stopping() || self.base.data["live"] == true && st["live"] != true {
            return Err(STALE);
        }
        Ok(())
    }

    // From here until return, only the final state transition or atomic
    // file swap is allowed. Checkpoints release the guard before remote I/O.
    pub(super) fn seal(&mut self, st: &mut Value) -> Result<()> {
        #[cfg(test)]
        if self.detached {
            return Ok(());
        }
        if self.writer.is_some() {
            return Ok(());
        }
        let guard = self.owner.writer.lock().map_err(|_| LOCKED)?;
        let latest = self.owner.revision();
        let from = &self.base.data;
        let now = &latest.data;
        let k = self.key;
        if now["_upgrades"][k] != from["_upgrades"][k]
            || now["_revisions"][k] != from["_revisions"][k]
            || from["_upgrades"][k].is_null()
                && ["retry", "switch", "rejected", "later"]
                    .iter()
                    .any(|name| now["_quality"][*name][k] != from["_quality"][*name][k])
        {
            return Err(STALE);
        }
        let job = &st["_upgrades"][k];
        if job.is_object() && from["_upgrades"][k]["tag"] != job["tag"] {
            if now["live"] != true || self.owner.stopping() {
                return Err(STALE);
            }
            if downloads::collides(&now["jobs"], job) {
                return Err(downloads::DUPLICATE);
            }
        }
        if !Arc::ptr_eq(&latest, &self.base) {
            let mut next = now.clone();
            copy_edit(from, st, &mut next, "_upgrades", k);
            let old = &from["_quality"];
            let edited = &st["_quality"];
            for field in [
                "titles",
                "bindRetries",
                "retry",
                "later",
                "errors",
                "explanation",
            ] {
                if old[field].get(k) != edited[field].get(k) {
                    copy_edit(old, edited, &mut next["_quality"], field, k);
                }
            }
            for field in ["owner", "active", "release"] {
                if old[field] != edited[field] {
                    next["_quality"][field] = edited[field].clone();
                }
            }
            for (tag, receipt) in entries(&edited["cleanup"]) {
                if old["cleanup"][tag] != *receipt {
                    next["_quality"]["cleanup"][tag] = receipt.clone();
                }
            }
            *st = next;
        }
        self.writer = Some(guard);
        Ok(())
    }

    pub(super) fn begin_switch(&mut self, st: &mut Value, intent: Value) -> Result<()> {
        self.seal(st)?;
        st["_switching"] = intent;
        self.owner.commit(st)?;
        self.base = self.owner.revision();
        Ok(())
    }

    pub(super) fn checkpoint(&mut self, st: &mut Value) -> Result<()> {
        self.seal(st)?;
        let saved = self.owner.commit(st);
        self.base = self.owner.revision();
        self.writer = None;
        saved
    }
}

fn copy_edit(before: &Value, local: &Value, out: &mut Value, map: &str, key: &str) {
    if before[map].get(key) != local[map].get(key) {
        if let Some(value) = local[map].get(key) {
            out[map][key] = value.clone();
        } else {
            remove(&mut out[map], key);
        }
    }
}

pub(crate) fn execute(owner: &Acquisition, b: &Value) -> Result<Value> {
    let op = s(&b["op"]);
    let quick = matches!(op, "plan" | "defer" | "upgrade");
    let key = if op == "defer" {
        s(&b["itemId"])
    } else {
        s(&b["_movie"]["itemId"])
    };
    let _transfer = if quick {
        None
    } else {
        match owner.transfers.try_lock() {
            Ok(guard) => Some(guard),
            Err(_) if op == "cancel" => {
                // Cancellation invalidates an in-flight poll or staged file.
                // Never forget an unresolved create request.
                let _writer = owner.writer.lock().map_err(|_| LOCKED)?;
                let mut st = owner.read();
                let job = &st["_upgrades"][key];
                if key.is_empty()
                    || !b["tag"].is_string()
                    || job["tag"] != b["tag"]
                    || job["state"] == "提交中"
                    || job["state"] == "等待迅雷确认"
                {
                    return Err(STALE);
                }
                super::cancel(&mut st, key, true);
                owner.commit(&st)?;
                let _ = owner.wake.try_send(());
                return Ok(serde_json::json!({"cancelled":true}));
            }
            Err(_) => return Err("画质任务处理中，请稍后重试"),
        }
    };
    let mut work = Work::new(owner, key);
    if quick {
        work.writer = Some(owner.writer.lock().map_err(|_| LOCKED)?);
        work.base = owner.revision();
    }
    let mut state = work.base.data.clone();
    let result = match dispatch(&mut work, &mut state, b) {
        Err(e) if owner.revision().data["_switching"].is_object() => {
            let mut saved = owner.read();
            super::timeline::recover(&mut saved).inspect_err(|_| owner.shutdown())?;
            owner.commit(&saved)?;
            return Err(e);
        }
        other => other?,
    };
    work.seal(&mut state)?;
    if state != owner.revision().data {
        owner.commit(&state)?;
        let _ = owner.wake.try_send(());
    }
    Ok(result)
}

#[cfg(test)]
#[path = "../../tests/unit/quality/transaction/tests.rs"]
mod tests;
