//! Keep failed releases separate from the short-lived retry queue. A fresh
//! catalogue binding must never inherit another file's failed releases.
use super::{cleanup, finish, transaction::Work};
use crate::{
    Result, delivery,
    downloads::{self, Qb, engine},
    entries, id, merge, now, num, project, recovery, remove, rows, s, xunlei,
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    thread,
    time::Duration,
};
use unicode_normalization::UnicodeNormalization;

fn name(title: &str) -> String {
    if title.starts_with("私密视频 ") {
        return String::new();
    }
    title
        .nfkc()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

// An index without seed counts is common. Only a confirmed stall of the
// same torrent can delay submission. Similar releases affect ordering only.
pub(super) struct Availability {
    stalled: HashMap<String, i64>,
    recent: HashSet<String>,
    standby: Option<String>,
    weak: HashSet<String>,
    moving: HashSet<String>,
}

const STALL_COOLDOWN: i64 = 3600;
pub(crate) const COOLING: &str = "近期停滞，等待资源恢复";

// Keep the normalized title and number positions. Scope the hint to the
// same work, never to a whole index, uploader or subtitle group.
fn family(title: &str) -> String {
    name(title)
        .chars()
        .map(|c| if c.is_ascii_digit() { '#' } else { c })
        .collect()
}

impl Availability {
    pub(super) fn for_work(st: &Value, k: &str, time: i64, reference: &Value) -> Self {
        let q = &st["_quality"];
        let mut stalled = HashMap::new();
        let mut recent = HashSet::new();
        let mut failures = HashMap::<String, HashSet<&str>>::new();
        let same_work = |item: &Value| !s(reference).is_empty() && item["ref"] == *reference;
        for (_, history) in entries(&q["rejected"]) {
            for (hash, attempt) in entries(&history["attempts"]) {
                let at = num(&attempt["at"]);
                if s(&attempt["reason"]).starts_with("下载停滞")
                    && (0..86400).contains(&(time - at))
                    && num(&q["available"][hash]) <= at
                {
                    let last = stalled.entry(hash.clone()).or_insert(at);
                    *last = (*last).max(at);
                    if same_work(history) {
                        let key = family(s(&history["versions"][hash]));
                        if !key.is_empty() {
                            failures.entry(key).or_default().insert(hash);
                        }
                    }
                }
            }
        }
        for (hash, at) in entries(&q["available"]) {
            if (0..21600).contains(&(time - num(at))) {
                recent.insert(hash.clone());
            }
        }
        let weak = failures
            .into_iter()
            .filter_map(|(key, ids)| (ids.len() >= 2).then_some(key))
            .collect();
        let moving = entries(&st["_upgrades"])
            .filter(|(_, j)| {
                same_work(j)
                    && j["_parkedUntil"].is_null()
                    && num(&j["speed"]) >= SLOW_RATE
                    && j["progress"].as_f64().is_some_and(|p| p > 0.)
            })
            .map(|(_, j)| family(s(&j["version"]["title"])))
            .filter(|x| !x.is_empty())
            .collect();
        let standby = downloads::digest(s(&q["standby"][k]["_expected"]));
        Self {
            stalled,
            recent,
            standby,
            weak,
            moving,
        }
    }

    pub(super) fn retry_at(&self, hash: &str) -> i64 {
        self.stalled.get(hash).map_or(0, |t| t + STALL_COOLDOWN)
    }

    // A URL is only a ranking hint. The submitted manifest is still
    // independently hashed and checked against the downloader receipts.
    pub(super) fn digest(release: &Value) -> Option<String> {
        let url = s(&release["url"]);
        downloads::digest(s(&release["episodeFile"]["digest"]))
            .or_else(|| downloads::magnet(url))
            .or_else(|| {
                let path = url.strip_prefix("https://mikanani.me/Download/")?;
                let (date, file) = path.split_once('/')?;
                if date.is_empty() || !date.bytes().all(|c| c.is_ascii_digit()) {
                    return None;
                }
                downloads::digest(file.strip_suffix(".torrent")?)
            })
    }

    pub(super) fn rank(&self, history: &Value, version: &Value, hash: &str) -> i64 {
        if self.standby.as_deref() == Some(hash) {
            return -1;
        }
        if self.stalled.contains_key(hash)
            || entries(&history["attempts"]).any(|(id, attempt)| {
                s(&attempt["reason"]).starts_with("下载停滞")
                    && num(&history["cooldown"][id]) > now()
                    && !s(&history["versions"][id]).is_empty()
                    && history["versions"][id] == name(s(&version["title"]))
            })
        {
            return 0;
        }
        if num(&version["seeders"]) > 0 || self.recent.contains(hash) {
            2
        } else {
            let key = family(s(&version["title"]));
            if self.moving.contains(&key) {
                2
            } else if self.weak.contains(&key) {
                0
            } else {
                1
            }
        }
    }
}

// Resolve aliases again after reading the torrent payload. A queued offer
// can outlive a failed attempt on another episode in the same pack.
pub(crate) fn cooling(st: &Value, hash: &str, time: i64) -> bool {
    let q = &st["_quality"];
    entries(&q["rejected"]).any(|(_, history)| {
        let attempt = &history["attempts"][hash];
        let at = num(&attempt["at"]);
        (0..STALL_COOLDOWN).contains(&(time - at))
            && num(&q["available"][hash]) <= at
            && s(&attempt["reason"]).starts_with("下载停滞")
    })
}

pub(super) fn confirmed(q: &mut Value, job: &Value) {
    if let Some(hash) = downloads::digest(s(&job["_expected"])) {
        let time = now();
        if let Some(rows) = q["available"].as_object_mut() {
            rows.retain(|_, at| (0..21600).contains(&(time - num(at))));
        }
        q["available"][hash] = json!(time);
    }
}

pub(super) fn retryable(reason: &str) -> bool {
    reason.starts_with("核验未通过") || reason.starts_with("下载停滞")
}

pub(crate) fn excluded(
    history: &Value,
    original: &Value,
    reference: &Value,
    title: &str,
    hash: &str,
) -> bool {
    if history["original"] != *original || history["ref"] != *reference {
        return false;
    }
    let title = name(title);
    entries(&history["versions"]).any(|(key, v)| {
        let attempt = &history["attempts"][key];
        if num(&history["retrySince"]) > num(&attempt["at"])
            && (attempt.is_null() || retryable(s(&attempt["reason"])))
        {
            return false;
        }
        let until = &history["cooldown"][key];
        (key == hash || !title.is_empty() && v == &title) && (until.is_null() || num(until) > now())
    })
}

// Import only known outcomes. Old monthly counters do not identify the missing rows.
pub(super) fn retain_legacy(q: &mut Value) {
    let mut recent = rows(&q["recent"]).to_vec();
    let mut failures = Vec::new();
    for row in &mut recent {
        let reason = s(&row["state"]);
        if !reason.starts_with("下载停滞")
            && !reason.starts_with("核验未通过")
            && !reason.contains("失败")
            && !reason.contains("不可用")
            && !reason.contains("超时")
        {
            continue;
        }
        let key = s(&row["movieId"]).to_owned();
        if reason.starts_with("下载停滞") && num(&row["at"]) > 0 {
            let release = name(s(&row["version"]["title"]));
            let history = &mut q["rejected"][&key];
            let versions = history["versions"].clone();
            for (hash, title) in entries(&versions) {
                if !release.is_empty() && title == &release && history["attempts"][hash].is_null() {
                    history["cooldown"][hash] = json!(num(&row["at"]).saturating_add(86400));
                }
            }
        }
        row["failed"] = json!(true);
        row["tag"] = json!(format!("result-{key}-{}", id()));
        failures.push(row.clone());
    }
    q["recent"] = json!(recent);
    q["failures"] = json!(failures);
}

pub(super) fn reject(st: &mut Value, k: &str, reason: &str) -> Value {
    cleanup::abandon(st, k);
    let job = st["_upgrades"][k].clone();
    let Some(hash) = downloads::digest(s(&job["_expected"])) else {
        return finish(st, k, reason, false);
    };
    let title = job["title"].clone();
    let release = job["version"]["title"].clone();
    let binding = project(&job, &["original", "ref"]);
    let q = &mut st["_quality"];
    let history = &mut q["rejected"][k];
    if project(history, &["original", "ref"]) != binding {
        *history = binding;
    }
    history["versions"][&hash] = json!(name(s(&release)));
    remove(&mut history["cooldown"], &hash);
    if reason.starts_with("下载") {
        history["cooldown"][&hash] = json!(now() + 86400);
    }
    let detail = project(&job, &["transferDetail", "previousTransfer"]);
    let mut attempt =
        json!({"at":now(),"reason":reason,"submittedAt":job["at"],"downloader":engine(&job)});
    merge(&mut attempt, detail.clone());
    history["attempts"][hash] = attempt;
    let count = num(&q["switch"][k]["count"]);
    if !release.is_string() {
        return finish(st, k, reason, false);
    }
    if count >= 2 {
        if restore(st, k) {
            return json!({"waiting":true});
        }
        return finish(st, k, &format!("{reason}，已换源两次"), false);
    }
    q["switch"][k] = json!({"count":count+1,"reason":reason,"release":release,"submittedAt":job["at"],"downloader":engine(&job)});
    merge(&mut q["switch"][k], detail);
    if job["_stopping"] == true {
        q["switch"][k]["stoppedAt"] = json!(now());
    }
    q["manual"][k] = title;
    for field in ["later", "retry"] {
        remove(&mut q[field], k);
    }
    remove(&mut st["_upgrades"], k);
    json!({"retrying":true,"reason":reason})
}

const OVERFLOW: &str = "迅雷下载位已满，未开始的排队任务转交 qBittorrent";

fn untouched(job: &Value, task: &Value) -> bool {
    task["progress"] == 0.0
        && num(&task["dlspeed"]) == 0
        && num(&task["downloaded"]) == 0
        && delivery::root("xunlei").is_ok_and(|base| {
            let path = base.join(s(&job["tag"]));
            path.canonicalize().is_ok_and(|p| p == path)
                && path.read_dir().is_ok_and(|mut dir| dir.next().is_none())
        })
}

// Older versions could fill every slot with Xunlei receipts. Rebalance
// only unstarted overflow, never an active or manually paused transfer.
pub(super) fn rebalance(
    work: &mut Work<'_>,
    st: &mut Value,
    k: &str,
    task: &Value,
) -> Result<bool> {
    let job = &st["_upgrades"][k];
    if task["state"] != "queuedDL"
        || !job["_xl"]["id"].is_string()
        || job["_stopping"] == true
        || now().saturating_sub(num(&job["at"])) < 60
        || downloads::xunlei_load(st) <= downloads::XUNLEI_SLOTS
        || !untouched(job, task)
        || !downloads::enabled()
    {
        return Ok(false);
    }
    let (qb, tasks) = Qb::poll();
    if !qb.can_take_over(job)
        || downloads::contains_hash(&tasks, s(&job["_expected"]))
        || !qb.online()
    {
        return Ok(false);
    }
    let fresh = xunlei::observed(job)?;
    if fresh["state"] != "queuedDL" || !untouched(job, &fresh) {
        return Ok(false);
    }
    let job = &mut st["_upgrades"][k];
    job["transferDetail"] = json!(OVERFLOW);
    job["_rebalance"] = json!(true);
    job["_stopping"] = json!(true);
    work.checkpoint(st)?;
    let job = &mut st["_upgrades"][k];
    let latest = xunlei::receipt(job)?;
    if latest["state"] != "queuedDL" || !untouched(job, &latest) {
        remove(job, "_rebalance");
        remove(job, "_stopping");
        remove(job, "transferDetail");
        return Ok(true);
    }
    xunlei::control(job, "stop")?;
    Ok(true)
}

// Keep the release eligible until qB has tried it. A distinct tag lets the
// cleanup worker identify the old transfer independently of the new one.
pub(super) fn download_failed(
    work: &mut Work<'_>,
    st: &mut Value,
    k: &str,
    reason: &str,
) -> Result<Value> {
    let job = &st["_upgrades"][k];
    if !job["_xl"].is_object() || !downloads::enabled() {
        work.seal(st)?;
        return Ok(reject(st, k, reason));
    }
    let (qb, tasks) = Qb::poll();
    if !qb.can_take_over(job) {
        if now() - num(&job["at"]) > 48 * 3600 {
            work.seal(st)?;
            return Ok(reject(st, k, reason));
        }
        st["_upgrades"][k]["state"] = json!("等待 qBittorrent");
        st["_quality"]["retry"][k] = json!(now() + 300);
        return Ok(json!({"waiting":true}));
    }
    if downloads::contains_hash(&tasks, s(&job["_expected"])) {
        work.seal(st)?;
        return Ok(reject(st, k, reason));
    }
    let mut next = project(
        job,
        &[
            "movieId",
            "kind",
            "title",
            "n",
            "number",
            "version",
            "original",
            "ref",
            "url",
            "english",
            "_expected",
            "_selectFeature",
            "_linkedBgm",
            "_linkedTarget",
        ],
    );
    next["previousTransfer"] = json!(job["transferDetail"].as_str().unwrap_or(reason));
    if job["_xl"]["id"].is_string() {
        let fresh = xunlei::receipt(&mut job.clone())?;
        if job["_rebalance"] == true && recovery::stopped(&fresh) && !untouched(job, &fresh) {
            // Xunlei began writing between the final check and the pause.
            // Resume that receipt instead of discarding partial data.
            let job = &mut st["_upgrades"][k];
            xunlei::control(job, "startTask")?;
            remove(job, "_stopping");
            remove(job, "_rebalance");
            remove(job, "transferDetail");
            return Ok(json!({"waiting":true}));
        }
        if num(&fresh["dlspeed"]) > 0
            || fresh["state"] != "error" && !(job["_stopping"] == true && recovery::stopped(&fresh))
        {
            st["_quality"]["retry"][k] = json!(now() + 30);
            return Ok(json!({"waiting":true}));
        }
        if job["_slowStop"] == true && job["progress"].as_f64().is_some_and(|p| p > 0.) {
            // Preserve Xunlei's original partial until qB actually succeeds.
            work.seal(st)?;
            park(st, k);
            if !seek_alternate(st, k) {
                return Ok(json!({"waiting":true}));
            }
        } else {
            cleanup::abandon(st, k);
        }
    }
    merge(
        &mut next,
        json!({"tag":format!("upgrade-{}",id()),"at":now(),"progress":0,"speed":0,"state":"等待下载器确认"}),
    );
    st["_upgrades"][k] = next;
    st["_quality"]["retry"][k] = json!(now() + 5);
    // A lost response must only lead to polling this tag, never another add.
    work.checkpoint(st)?;
    match qb.add(&st["_upgrades"][k], None, false) {
        Err("下载器拒绝任务") => {
            work.seal(st)?;
            Ok(reject(st, k, "下载失败，qBittorrent 拒绝任务"))
        }
        _ => Ok(json!({"waiting":true})),
    }
}

// Keep one confirmed, resumable partial while a different release is
// reviewed. It is not a live download and must never be selected as its own
// replacement, even when the source uses an alias URL.
pub(super) fn seek_alternate(st: &mut Value, k: &str) -> bool {
    let job = &st["_upgrades"][k];
    if !job["_parkedUntil"].is_number()
        || !job["progress"].as_f64().is_some_and(|p| p > 0. && p < 0.8)
        || downloads::digest(s(&job["_expected"])).is_none()
        || !st["_quality"]["standby"][k].is_null()
        || num(&job["_searches"]) >= 2
    {
        return false;
    }
    let mut saved = job.clone();
    saved["_searches"] = json!(num(&saved["_searches"]) + 1);
    remove(&mut st["_upgrades"], k);
    let q = &mut st["_quality"];
    q["manual"][k] = saved["title"].clone();
    q["standby"][k] = saved;
    for field in ["later", "retry"] {
        remove(&mut q[field], k);
    }
    true
}

pub(super) fn restore(st: &mut Value, k: &str) -> bool {
    let q = &mut st["_quality"];
    if !q["standby"][k].is_object() {
        return false;
    }
    let mut job = q["standby"][k].take();
    remove(&mut q["standby"], k);
    for field in ["later", "switch", "errors", "explanation"] {
        remove(&mut q[field], k);
    }
    job["transferDetail"] = json!("没有可用的替代版本，保留原断点，稍后续传");
    q["retry"][k] = job["_parkedUntil"].clone();
    q["manual"][k] = job["title"].clone();
    st["_upgrades"][k] = job;
    true
}

pub(super) fn discard_standby(st: &mut Value, k: &str) {
    if st["_quality"]["standby"][k].is_object() {
        let saved = st["_quality"]["standby"][k].take();
        remove(&mut st["_quality"]["standby"], k);
        let current = st["_upgrades"][k].take();
        st["_upgrades"][k] = saved;
        cleanup::abandon(st, k);
        st["_upgrades"][k] = current;
    }
}

const SLOW_RATE: i64 = 16 * 1024;
const SLOW_WINDOW: i64 = 600;

// An empty online swarm gets a short two-sample trial under contention.
// Unknown availability, partial files and downloads with no backlog retain
// their ordinary grace periods.
pub(super) fn window_for(t: &Value, configured: i64, waiting: bool) -> i64 {
    let normal = stall_window(t, configured);
    if waiting
        && t["state"] == "stalledDL"
        && t["num_seeds"] == 0
        && t["availability"].as_f64() == Some(0.)
        && t["progress"].as_f64() == Some(0.)
        && t["downloaded"] == 0
        && t["completed"] == 0
    {
        normal.min(45)
    } else {
        normal
    }
}

pub(super) fn next_poll(j: &Value, time: i64) -> i64 {
    if j["_stopping"] == true {
        return time + 3;
    }
    if j["_xl"].is_null() {
        let w = &j["_watch"];
        if w["since"].is_number() && num(&w["window"]) > 0 {
            return (num(&w["since"]) + num(&w["window"])).clamp(time + 2, time + 30);
        }
        if j["progress"].as_f64() == Some(0.)
            && num(&j["speed"]) == 0
            && (0..120).contains(&(time - num(&j["at"])))
        {
            return time + 5;
        }
    }
    time + 30
}

pub(super) fn stall_window(t: &Value, configured: i64) -> i64 {
    if t["progress"].as_f64() == Some(0.) && t["num_seeds"] == 0 {
        // A known empty swarm can be released sooner. Unknown availability
        // (including qB's -1 sentinel) retains the normal grace period.
        if t["availability"].as_f64() == Some(0.) && t["state"] == "stalledDL" {
            return configured.min(90);
        }
        configured.min(180)
    } else {
        configured.min(300)
    }
}

// A rate spike is not a window of sustained progress. Prefer completed
// bytes over wire traffic; Xunlei may only supply whole percentages.
fn measurement(job: &Value, t: &Value) -> Option<(&'static str, i64, i64)> {
    let p = t["progress"].as_f64()?;
    let xl = job["_xl"].is_object();
    if !matches!(s(&t["state"]), "downloading" | "stalledDL" | "forcedDL")
        || !(0.0..if xl { 0.5 } else { 0.95 }).contains(&p)
        || !t["dlspeed"].is_i64()
        || num(&t["dlspeed"]) < 0
    {
        return None;
    }
    for field in ["completed", "downloaded"] {
        if let Some(n) = t[field].as_i64().filter(|n| *n >= 0) {
            return Some((field, n, 0));
        }
    }
    let size = num(&job["version"]["size"]);
    (xl && size > 0).then_some(("percent", (size as f64 * p) as i64, size / 100 + 1))
}

pub(super) fn slow_due(job: &mut Value, t: &Value, time: i64) -> bool {
    let Some((kind, bytes, rounding)) = measurement(job, t) else {
        remove(job, "_slowWatch");
        return false;
    };
    let window = if job["_xl"].is_object() {
        // Very large files need a longer observation before one percent
        // can establish that the upper bound is actually below the limit.
        SLOW_WINDOW.max(rounding / SLOW_RATE + 1)
    } else {
        300
    };
    let watch = &mut job["_slowWatch"];
    let elapsed = time - num(&watch["since"]);
    let delta = bytes - num(&watch["bytes"]);
    let progressed = delta.saturating_add(rounding);
    if watch["kind"] != kind
        || !(0..=120).contains(&(time - num(&watch["last"])))
        || elapsed < 0
        || delta < 0
        || elapsed >= window && progressed >= elapsed.saturating_mul(SLOW_RATE)
    {
        *watch = json!({"kind":kind,"since":time,"last":time,"bytes":bytes});
        return false;
    }
    watch["last"] = json!(time);
    if elapsed < window {
        return false;
    }
    watch["rate"] = json!(progressed / elapsed);
    num(&t["dlspeed"]) < SLOW_RATE
}

pub(super) fn park(st: &mut Value, k: &str) {
    let job = &mut st["_upgrades"][k];
    let count = num(&job["_parks"]).clamp(0, 3);
    let until = now() + (1800 << count);
    for key in ["_stopping", "_watch", "_slowWatch", "_slowStop"] {
        remove(job, key);
    }
    job["_parks"] = json!(count + 1);
    job["_parkedUntil"] = json!(until);
    job["state"] = json!("已暂停，保留进度");
    job["speed"] = json!(0);
    st["_quality"]["retry"][k] = json!(until);
}

pub(super) fn waiting(st: &Value, time: i64) -> bool {
    let q = &st["_quality"];
    entries(&q["later"])
        .any(|(id, v)| v == true && st["_upgrades"][id].is_null() && num(&q["retry"][id]) <= time)
}

// A stop request is durable before
// sending it, and no replacement may start until the original has stopped.
pub(super) fn stalled(
    work: &mut Work<'_>,
    st: &mut Value,
    qb: &Qb,
    k: &str,
    t: &Value,
) -> Result<bool> {
    let waiting = waiting(st, now());
    let allow_xl = st["_quality"]["standby"][k].is_null();
    let j = &mut st["_upgrades"][k];
    let xl = j["_xl"].is_object();
    let measured;
    let t = if xl && recovery::stalled(t) {
        measured = xunlei::observed(j)?;
        &measured
    } else {
        t
    };
    if j["_stopping"] == true {
        if recovery::stopped(t) {
            // A late piece can arrive between the stop request and its
            // acknowledgement. Preserve it instead of rejecting the hash.
            if !xl && j["_watch"]["point"].is_array() && j["_watch"]["point"] != recovery::point(t)
            {
                j["transferDetail"] = json!("暂停确认前进度已变化，保留断点");
                park(st, k);
                return Ok(false);
            }
            return Ok(true);
        }
        if (!recovery::stalled(t)
            && !(j["_slowStop"] == true
                && measurement(j, t).is_some()
                && num(&t["dlspeed"]) < SLOW_RATE))
            || j["_watch"]["point"] != recovery::point(t)
        {
            remove(j, "_slowStop");
            remove(j, "_slowWatch");
            remove(j, "transferDetail");
            remove(j, "_stopping");
            remove(j, "_rebalance");
            remove(j, "_watch");
            return Ok(false);
        }
    }
    let configured = recovery::seconds("QB_STALL_SECONDS");
    let window = if xl {
        configured
    } else {
        window_for(t, configured, waiting)
    };
    let slow_stop = if configured > 0 && waiting && (!xl || allow_xl && downloads::enabled()) {
        slow_due(j, t, now())
    } else {
        remove(j, "_slowWatch");
        false
    };
    if window == 0 || !(slow_stop || recovery::stalled(t)) || !xl && !qb.online() {
        remove(j, "_watch");
        if slow_stop {
            remove(j, "_slowWatch");
        }
        return Ok(false);
    }
    if !slow_stop {
        // Do not retroactively apply the short empty-swarm deadline to
        // time spent connected to a seed or with unknown availability.
        if num(&j["_watch"]["window"]) > window {
            remove(j, "_watch");
        }
        let due = recovery::observe(j, t, window, now());
        if j["_watch"].is_object() {
            j["_watch"]["window"] = json!(window);
        }
        if !due {
            return Ok(false);
        }
    }
    if xl && slow_stop {
        let (other, tasks) = Qb::poll();
        if !other.can_take_over(j)
            || !other.online()
            || downloads::contains_hash(&tasks, s(&j["_expected"]))
        {
            return Ok(false);
        }
    }
    let tasks;
    let observed;
    let fresh = if xl {
        observed = xunlei::observed(j)?;
        &observed
    } else {
        tasks = qb.tasks()?;
        let Some(fresh) = downloads::task(&tasks, j)? else {
            return Ok(false);
        };
        fresh
    };
    let still_due = if slow_stop {
        slow_due(j, fresh, now())
    } else {
        recovery::stalled(fresh) && (xl || window_for(fresh, configured, waiting) <= window)
    };
    if (!slow_stop && recovery::point(fresh) != recovery::point(t)) || !still_due {
        remove(j, "_watch");
        return Ok(false);
    }
    let percent = fresh["progress"].as_f64().unwrap_or_default() * 100.;
    let mut detail = if slow_stop {
        j["_slowStop"] = json!(true);
        j["_watch"]["point"] = recovery::point(fresh);
        format!(
            "{} · 持续低速 {} 秒，进度 {percent:.2}%，平均速度不超过 {} B/s",
            engine(j),
            now() - num(&j["_slowWatch"]["since"]),
            num(&j["_slowWatch"]["rate"])
        )
    } else {
        format!(
            "{} · 连续 {window} 秒无进展，进度 {percent:.2}%，速度 0 B/s",
            engine(j)
        )
    };
    for (field, label) in [("num_seeds", "已连接种子"), ("num_leechs", "已连接下载者")] {
        if let Some(n) = fresh[field].as_u64() {
            detail.push_str(&format!("，{label} {n}"));
        }
    }
    if !xl && let Some(n) = fresh["availability"].as_f64().filter(|n| *n >= 0.) {
        detail.push_str(&format!("，可用度 {n:.3}"));
    }
    j["transferDetail"] = json!(detail);
    j["_stopping"] = json!(true);
    work.checkpoint(st)?;
    if xl {
        let job = &mut st["_upgrades"][k];
        xunlei::control(job, "stop")?;
        return Ok(recovery::stopped(&xunlei::receipt(job)?));
    }
    qb.action("stop", fresh)?;
    // qB may acknowledge stop before publishing stoppedDL. Give it a
    // bounded grace period outside the writer. Never discard late progress.
    for delay in [0, 200, 500] {
        if delay > 0 {
            thread::sleep(Duration::from_millis(delay));
        }
        let tasks = qb.tasks()?;
        let Some(ack) = downloads::task(&tasks, &st["_upgrades"][k])? else {
            break;
        };
        if recovery::point(ack) != recovery::point(fresh) {
            break;
        }
        if recovery::stopped(ack) {
            return Ok(true);
        }
    }
    Ok(false)
}
