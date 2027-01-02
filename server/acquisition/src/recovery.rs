//! A second source is offered stopped. Persist each transition before sending
//! a command so a timeout or restart cannot replay an ambiguous side effect.
use crate::{
    Acquisition, Result,
    commands::event,
    delivery,
    downloads::{self, Qb, task},
    entries, id, merge,
    model::{active, busy},
    now, num, project, remove, rows, s, scheduler, var,
};
use serde_json::{Value, json};

pub(crate) fn seconds(key: &str) -> i64 {
    let n = var(key).parse().unwrap_or(900);
    if key == "QB_STALL_SECONDS" && n == 0 {
        0
    } else {
        n.clamp(5, 86400)
    }
}
pub(crate) fn point(t: &Value) -> Value {
    json!([
        t["progress"],
        t["downloaded"],
        t["completed"],
        t["amount_left"]
    ])
}
pub(crate) fn stopped(t: &Value) -> bool {
    matches!(s(&t["state"]), "stoppedDL" | "pausedDL")
}
fn downloading(t: &Value) -> bool {
    matches!(
        s(&t["state"]),
        "downloading" | "forcedDL" | "stalledDL" | "metaDL" | "forcedMetaDL"
    )
}
pub(crate) fn stalled(t: &Value) -> bool {
    downloading(t)
        && t["dlspeed"] == 0
        && t["progress"]
            .as_f64()
            .is_some_and(|n| (0.0..1.0).contains(&n))
}
fn pending(st: &Value, j: &Value) -> Vec<i64> {
    let history = &st["history"][s(&j["key"])];
    let episodes = if j["_pack"].is_object() {
        rows(&j["_episodes"])
    } else {
        std::slice::from_ref(&j["n"])
    };
    episodes
        .iter()
        .map(num)
        .filter(|n| history[n.to_string()].is_null())
        .collect()
}

fn enabled(st: &Value, j: &Value) -> bool {
    let v = &st["shows"][s(&j["key"])];
    let pending = pending(st, j);
    st["live"] == true
        && v["enabled"] == true
        && j["_manual"] != true
        && active(j)
        && !pending.is_empty()
        && pending.iter().all(|n| {
            !rows(&v["locked"]).contains(&json!(n)) && !rows(&v["skip"]).contains(&json!(n))
        })
}
pub(crate) fn missing(st: &Value, j: &Value) -> bool {
    let k = s(&j["key"]);
    let v = &st["shows"][k];
    let busy = busy(st, k);
    let pending = pending(st, j);
    enabled(st, j)
        && pending
            .iter()
            .all(|ep| busy.iter().filter(|n| *n == ep).count() == 1)
        && delivery::guard("stage").is_ok()
        && delivery::guard(s(&v["kind"])).is_ok()
        && delivery::inventory(v).is_ok_and(|have| pending.iter().all(|n| !have.contains(n)))
}

fn failed_xunlei(job: &Value) -> bool {
    job["_xl"].is_object()
        && job["state"] == "异常"
        && job["error"] == crate::xunlei::DOWNLOAD_FAILED
}

// Manual retry shortens only the observation window. All ownership, zero-speed,
// inventory and fresh progress checks still apply.
pub(crate) fn request(st: &mut Value, tag: &str) -> Result<()> {
    let job = &st["jobs"][tag];
    if job["tag"] != tag
        || job["_swap"].is_object()
        || !enabled(st, job)
        || num(&job["_switches"]) >= 2
        || !downloading(job) && !failed_xunlei(job)
        || job["speed"] != 0
    {
        return Err("当前任务不符合停滞换源条件");
    }
    st["jobs"][tag]["_switchRequested"] = json!(now());
    Ok(())
}

fn source(tasks: &[Value], job: &Value) -> Result<Option<Value>> {
    if job["_xl"].is_object() {
        crate::xunlei::observed(job).map(Some)
    } else {
        Ok(task(tasks, job)?.cloned())
    }
}

fn control(qb: &Qb, job: &Value, task: &Value, action: &str) -> Result<()> {
    if !job["_xl"].is_object() {
        return qb.action(action, task);
    }
    let mut original = job.clone();
    remove(&mut original, "_swap");
    crate::xunlei::control(
        &mut original,
        if action == "stop" {
            "stop"
        } else {
            "startTask"
        },
    )
}

fn limit() -> usize {
    var("DOWNLOAD_CONCURRENCY")
        .parse::<usize>()
        .unwrap_or(5)
        .clamp(1, 64)
}

fn owned(st: &Value, qb: bool) -> usize {
    entries(&st["jobs"])
        .filter(|(_, j)| active(j) && j["_manual"] != true && (qb || j["_xl"].is_object()))
        .count()
}

fn external(st: &Value, tasks: &[Value]) -> usize {
    tasks
        .iter()
        .filter(|t| {
            (downloading(t) || t["state"] == "queuedDL")
                && !crate::s(&t["tags"])
                    .split(',')
                    .any(|tag| st["jobs"][tag.trim()].is_object())
        })
        .count()
}

// A successful delivery frees a slot immediately. Uncertain submissions,
// rejected releases and standby offers still count towards the burst limit.
// None means pausing an upgrade cannot help.
pub(crate) fn shortage(st: &Value, tasks: &[Value], qb: bool) -> Option<usize> {
    let max = limit();
    let owned = owned(st, qb);
    if owned >= max || recent(st, false, qb) >= max {
        return None;
    }
    Some((owned + external(st, tasks) + 1).saturating_sub(max))
}

pub(crate) fn slots(st: &Value, tasks: &[Value], qb: bool) -> bool {
    shortage(st, tasks, qb) == Some(0)
}

fn anime_in_flight(st: &Value) -> bool {
    entries(&st["jobs"]).any(|(_, j)| {
        active(j) && j["_manual"] != true && st["shows"][s(&j["key"])]["kind"] == "anime"
    })
}

// An unfilled gap alone never reserves a download. Once a subscription
// owns a slot, prevent a quality start from immediately taking it back.
pub(crate) fn quality_budget(st: &Value) -> usize {
    if !anime_in_flight(st) {
        return usize::MAX;
    }
    let qb = entries(&st["_upgrades"])
        .filter(|(_, j)| j["_xl"].is_null() && j["_parkedUntil"].is_null())
        .count();
    limit().saturating_sub(owned(st, true) + qb)
}

pub(crate) fn quality_slot(st: &Value, tasks: &[Value]) -> bool {
    !anime_in_flight(st) || owned(st, true) + external(st, tasks) < limit()
}

fn recent(st: &Value, include_finished: bool, qb: bool) -> usize {
    entries(&st["jobs"])
        .filter(|(_, j)| {
            (qb || j["_xl"].is_object())
                && (j["state"] != "完成" || include_finished && j["_parentTag"].is_null())
        })
        .map(|(_, j)| {
            usize::from(num(&j["at"]) > now() - 900)
                + usize::from(num(&j["_swap"]["next"]["at"]) > now() - 900)
        })
        .sum::<usize>()
}
pub fn capacity(st: &Value) -> bool {
    recent(st, true, true) < limit()
}
pub(crate) fn observe(j: &mut Value, t: &Value, window: i64, time: i64) -> bool {
    let watch = j["_watch"].take();
    if window == 0 || num(&j["_switches"]) >= 2 || (!stalled(t) && t["state"] != "error") {
        return false;
    }
    if t["state"] != "error" {
        let current = point(t);
        let since =
            if watch["point"] == current && (0..=120).contains(&(time - num(&watch["last"]))) {
                num(&watch["since"])
            } else {
                time
            };
        j["_watch"] = json!({"since":since,"point":current,"last":time});
        if time - since < window {
            return false;
        }
    }
    num(&j["_retryAfter"]) <= time
}
fn close(st: &mut Value, tag: &str, changed: bool) {
    let j = &mut st["jobs"][tag];
    let mut next = j["_swap"]["next"].take();
    remove(j, "_swap");
    let new = s(&next["tag"]).to_owned();
    let key = s(&j["key"]).to_owned();
    j["_retryAfter"] = json!(now() + seconds("QB_RETRY_SECONDS"));
    next["_retryAfter"] = j["_retryAfter"].clone();
    if changed {
        merge(j, json!({"state":"取消","speed":0,"_replaced":new}));
        remove(j, "error");
        next["state"] = json!("等待下载器");
        next["hash"] = next["_expected"].clone();
        let message = if next["_expected"] == j["_expected"] {
            next["previousTransfer"] =
                json!(j["transferDetail"].as_str().unwrap_or("迅雷未能下载"));
            "迅雷未能下载，已由 qBittorrent 接手同一版本"
        } else {
            "已切换同集来源，原件保留"
        };
        event(st, &key, message, true)
    } else {
        merge(&mut next, json!({"state":"取消","speed":0}));
        event(st, &key, "备选任务未启动，保留原任务", false)
    }
    st["jobs"][new] = next;
}
pub fn cancel(st: &mut Value, qb: &Qb, tag: &str, tasks: &[Value]) -> Result<()> {
    let standby = &st["jobs"][tag]["_swap"]["next"];
    if let Some(t) = task(tasks, standby)?
        && !stopped(t)
        && !downloads::completed(t)
    {
        qb.action("stop", t)?;
        if task(&qb.tasks()?, standby)?.is_some_and(|t| !stopped(t) && !downloads::completed(t)) {
            return Err("正在暂停备选任务，请稍后重试");
        }
    }
    close(st, tag, false);
    Ok(())
}
fn reconcile(service: &Acquisition, st: &mut Value, tag: &str, qb: &Qb) -> Result<()> {
    // Each transition advances to a later phase or returns to wait for qB.
    loop {
        let j = st["jobs"][tag].clone();
        let swap = &j["_swap"];
        let next = &swap["next"];
        let tasks = qb.tasks()?;
        let original = source(&tasks, &j)?;
        let old = original.as_ref();
        let new = task(&tasks, next)?;
        let expired = now() - num(&swap["at"]) >= 180;
        let phase = |st: &mut Value, name: &str| {
            merge(
                &mut st["jobs"][tag]["_swap"],
                json!({"phase":name,"at":now()}),
            );
            service.save_subscriptions(st)
        };
        if swap["cancel"] == true || !enabled(st, &j) {
            return cancel(st, qb, tag, &tasks);
        }
        match s(&swap["phase"]) {
            "offer" => {
                let Some(t) = new else {
                    if expired {
                        close(st, tag, false)
                    }
                    return Ok(());
                };
                if !stopped(t) {
                    return cancel(st, qb, tag, &tasks);
                }
                if next["_file"].is_object() || !missing(st, &j) || !qb.online() {
                    close(st, tag, false);
                    return Ok(());
                }
                if next["_selectFeature"].is_object() {
                    let mut prepared = next.clone();
                    match downloads::selection::prepare(qb, &mut prepared) {
                        Ok(true) => st["jobs"][tag]["_swap"]["next"] = prepared,
                        Ok(false) if downloads::magnet(s(&next["url"])).is_some() => {}
                        _ => {
                            close(st, tag, false);
                            return Ok(());
                        }
                    }
                }
                if swap["reason"] == "source" && old.is_none()
                    || matches!(s(&swap["reason"]), "unusable" | "selection")
                {
                    phase(st, "stop")?;
                    continue;
                }
                let Some(t) = old
                    .filter(|t| point(t) == swap["point"] && (stalled(t) || t["state"] == "error"))
                else {
                    close(st, tag, false);
                    return Ok(());
                };
                phase(st, "stop")?;
                // A failed Xunlei task is already inactive and rejects pause.
                if swap["reason"] != "xlFailed" {
                    control(qb, &j, t, "stop")?
                }
            }
            "stop" => {
                if swap["reason"] == "xlFailed"
                    && !old.is_some_and(|t| {
                        t["state"] == "error" && t["dlspeed"] == 0 && point(t) == swap["point"]
                    })
                {
                    close(st, tag, false);
                    return Ok(());
                }
                let paused = matches!(s(&swap["reason"]), "idle" | "error");
                if paused && !old.is_some_and(stopped) {
                    if expired {
                        close(st, tag, false)
                    }
                    return Ok(());
                }
                if !new.is_some_and(stopped)
                    || paused && old.is_some_and(|t| point(t) != swap["point"])
                    || !missing(st, &j)
                    || !qb.online()
                    || next["_file"].is_object()
                {
                    phase(st, "restore")?;
                    continue;
                }
                phase(st, "start")?;
                qb.action("start", new.unwrap())?
            }
            "start" | "check" => {
                if next["_selectFeature"].is_object() && new.is_some_and(stopped) && !expired {
                    let mut prepared = next.clone();
                    if downloads::selection::prepare(qb, &mut prepared)? {
                        st["jobs"][tag]["_swap"]["next"] = prepared;
                        phase(st, "check")?;
                        qb.action("start", new.unwrap())?;
                    }
                    return Ok(());
                }
                if new.is_some_and(|t| {
                    downloading(t)
                        || downloads::completed(t)
                        || matches!(s(&t["state"]), "queuedDL" | "allocating")
                }) {
                    if old.is_some_and(downloading) {
                        return cancel(st, qb, tag, &tasks);
                    }
                    close(st, tag, true);
                    return Ok(());
                }
                if !expired && !new.is_some_and(|t| t["state"] == "error") {
                    return Ok(());
                }
                phase(st, "restore")?
            }
            "restore" => {
                if let Some(t) = new.filter(|t| !stopped(t) && !downloads::completed(t)) {
                    qb.action("stop", t)?;
                    return Ok(());
                }
                if let Some(t) = old.filter(|t| stopped(t))
                    && matches!(s(&swap["reason"]), "idle" | "error")
                {
                    phase(st, "restoring")?;
                    control(qb, &j, t, "start")?
                } else {
                    close(st, tag, false);
                    return Ok(());
                }
            }
            "restoring" => {
                if expired || old.is_some_and(|t| !stopped(t)) {
                    close(st, tag, false)
                }
                return Ok(());
            }
            _ => return Err("无法核实换源阶段"),
        }
    }
}
fn eligible_source(next: &Value, tried: &[Value], hash: &str) -> bool {
    !next["_file"].is_object() && !tried.contains(&json!(hash))
}
// Only use the public hash already checked against the Xunlei receipt.
// For a partially delivered season keep the full manifest but select gaps only.
pub(crate) fn same_release(st: &Value, job: &Value) -> Option<Value> {
    let mut next = project(
        job,
        &[
            "title",
            "size",
            "score",
            "n",
            "_pack",
            "_movieLabel",
            "_selectFeature",
        ],
    );
    let hash = downloads::digest(s(&job["_expected"]))?;
    next["url"] = json!(format!("magnet:?xt=urn:btih:{hash}"));
    if job["_pack"].is_object() {
        let show = &st["shows"][s(&job["key"])];
        let gaps = pending(st, job);
        let groups = crate::season_packs::groups(show, &job["_pack"]).ok()?;
        let mut size = 0u64;
        for ep in &gaps {
            for name in groups.get(ep)? {
                size = size.checked_add(job["_pack"]["sizes"][name].as_u64()?)?;
            }
        }
        next["size"] = json!(size);
        next["n"] = json!(gaps.first()?);
        next["_episodes"] = json!(gaps);
        next["_selectFeature"] = project(show, &["kind", "season", "total", "title", "ref"]);
    }
    Some(next)
}

pub fn tick(service: &Acquisition, qb: &Qb, tasks: &[Value]) -> Result<()> {
    let initial = service.read();
    let mut online = None;
    for (tag, j) in entries(&initial["jobs"]).filter(|(_, j)| active(j)) {
        let guard = service.subscriptions.lock().unwrap();
        let mut st = service.read();
        if st["jobs"][tag] != *j || st["live"] != true {
            continue;
        }
        if j["_swap"].is_object() {
            let result = reconcile(service, &mut st, tag, qb);
            service.save_subscriptions(&st)?;
            result?;
            continue;
        }
        // The scheduler already polled Xunlei. Never interpret a missing
        // receipt, a manual pause or a pending submission as zero speed.
        if j["_xl"].is_object() && (!downloading(j) && !failed_xunlei(j) || j["speed"] != 0) {
            if j["_watch"].is_object() || j["_switchRequested"].is_number() {
                remove(&mut st["jobs"][tag], "_watch");
                remove(&mut st["jobs"][tag], "_switchRequested");
                service.save_subscriptions(&st)?;
            }
            continue;
        }
        let requested = (0..=120).contains(&(now() - num(&j["_switchRequested"])));
        let window = if requested || failed_xunlei(j) {
            5
        } else {
            seconds("QB_STALL_SECONDS")
        };
        let Ok(Some(ref t)) = source(tasks, j) else {
            if j["_xl"].is_object() && j["_watch"].is_object() {
                remove(&mut st["jobs"][tag], "_watch");
                service.save_subscriptions(&st)?;
            }
            continue;
        };
        let eligible = enabled(&st, j)
            && (!j["_xl"].is_object() || t["dlspeed"] == 0)
            && window > 0
            && (stalled(t) || t["state"] == "error")
            && *online.get_or_insert_with(|| qb.online());
        if !eligible {
            if j["_watch"].is_object() {
                remove(&mut st["jobs"][tag], "_watch");
                service.save_subscriptions(&st)?
            }
            continue;
        }
        if requested {
            remove(&mut st["jobs"][tag], "_retryAfter");
        }
        let due = observe(&mut st["jobs"][tag], t, window, now()) && capacity(&st);
        if due {
            remove(&mut st["jobs"][tag], "_switchRequested");
            st["jobs"][tag]["_retryAfter"] = json!(now() + seconds("QB_RETRY_SECONDS"))
        }
        service.save_subscriptions(&st)?;
        if !due || !missing(&st, j) {
            continue;
        }
        drop(guard);
        let key = s(&j["key"]);
        let mut copy = st.clone();
        remove(&mut copy["jobs"], tag);
        let mut show = copy["shows"][key].clone();
        let mut tried = rows(&j["_tried"]).to_vec();
        tried.push(t["hash"].clone());
        show["_exclude"] = json!(tried);
        let fallback = (j["_xl"].is_object()
            && j["_qbOffered"] != true
            && !downloads::contains_hash(tasks, s(&t["hash"])))
        .then(|| same_release(&st, j))
        .flatten();
        let same = fallback.is_some();
        let next = if same {
            fallback
        } else if j["_pack"].is_object() {
            crate::season_packs::replacement(&show, &copy, key, tasks)?
        } else {
            scheduler::review(service, &copy, key, &show)?
                .picks
                .remove(&num(&j["n"]))
        };
        let Some(mut next) = next else {
            continue;
        };
        if j["_pack"].is_object() && !rows(&next["_episodes"]).iter().map(num).eq(pending(&st, j)) {
            continue;
        }
        let url = s(&next["url"]);
        let (hash, data) = if let Some(hash) = downloads::magnet(url) {
            (hash, None)
        } else {
            let data = crate::discovery::payload(url)?;
            (
                downloads::torrent_hash(&data).ok_or("种子内容无效")?,
                Some(data),
            )
        };
        crate::season_packs::check_submission(&next, &hash)?;
        if !same && !eligible_source(&next, &tried, &hash) {
            continue;
        }
        let _guard = service.subscriptions.lock().unwrap();
        let mut current = service.read();
        if current["jobs"][tag] != st["jobs"][tag]
            || current["shows"][key] != st["shows"][key]
            || !missing(&current, j)
            || !capacity(&current)
        {
            continue;
        }
        let fresh = qb.tasks()?;
        if !source(&fresh, j)?.as_ref().is_some_and(|current| {
            point(current) == point(t)
                && current["hash"] == t["hash"]
                && (stalled(current) || current["state"] == "error")
        }) || downloads::contains_hash(&fresh, &hash)
            || !qb.online()
        {
            continue;
        }
        if same {
            current["jobs"][tag]["_qbOffered"] = json!(true);
        } else {
            tried.push(json!(hash));
        }
        let count = num(&j["_switches"]) + i64::from(!same);
        merge(
            &mut next,
            json!({"tag":format!("af-{}",id()),"key":key,"kind":show["kind"],"at":now(),"state":"提交中","progress":0,"_switches":count,"_tried":tried,"_expected":hash}),
        );
        downloads::selection::bind(&mut next, &show);
        let reason = if stalled(t) {
            "idle"
        } else if j["_xl"].is_object() {
            "xlFailed"
        } else {
            "error"
        };
        let original = &mut current["jobs"][tag];
        remove(original, "_watch");
        merge(
            original,
            json!({"_switches":count,"_tried":tried,"_swap":{"phase":"offer","next":next,"at":now(),"point":point(t),"reason":reason}}),
        );
        service.save_subscriptions(&current)?;
        qb.add(&next, data, true)?;
        reconcile(service, &mut current, tag, qb)?;
        service.save_subscriptions(&current)?;
        break;
    }
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/recovery/tests.rs"]
mod tests;
