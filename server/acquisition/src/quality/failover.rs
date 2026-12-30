//! Keep failed releases separate from the short-lived retry queue. A fresh
//! catalogue binding must never inherit another file's failed releases.
use super::{cleanup, engine, finish, transaction::Work};
use crate::{
    Result, delivery,
    downloads::{self, Qb},
    entries, id, merge, now, num, project, recovery, remove, rows, s, xunlei,
};
use serde_json::{Value, json};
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
        cleanup::abandon(st, k);
    }
    merge(
        &mut next,
        json!({"tag":format!("upgrade-{}",id()),"at":now(),"progress":0,"speed":0,"state":"等待下载器确认"}),
    );
    st["_upgrades"][k] = next;
    st["_quality"]["retry"][k] = json!(now() + 30);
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

// A stop request is durable before
// sending it, and no replacement may start until the original has stopped.
pub(super) fn stalled(
    work: &mut Work<'_>,
    st: &mut Value,
    qb: &Qb,
    k: &str,
    t: &Value,
) -> Result<bool> {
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
            return Ok(true);
        }
        if !recovery::stalled(t) || j["_watch"]["point"] != recovery::point(t) {
            remove(j, "transferDetail");
            remove(j, "_stopping");
            remove(j, "_rebalance");
            remove(j, "_watch");
            return Ok(false);
        }
    }
    let window = recovery::seconds("QB_STALL_SECONDS");
    if window == 0 || !recovery::stalled(t) || !xl && !qb.online() {
        remove(j, "_watch");
        return Ok(false);
    }
    if !recovery::observe(j, t, window, now()) {
        return Ok(false);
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
    if recovery::point(fresh) != recovery::point(t) || !recovery::stalled(fresh) {
        remove(j, "_watch");
        return Ok(false);
    }
    let percent = fresh["progress"].as_f64().unwrap_or_default() * 100.;
    let mut detail = format!(
        "{} · 连续 {window} 秒无进展，进度 {percent:.2}%，速度 0 B/s",
        engine(j)
    );
    for (field, label) in [("num_seeds", "已连接种子"), ("num_leechs", "已连接下载者")] {
        if let Some(n) = fresh[field].as_u64() {
            detail.push_str(&format!("，{label} {n}"));
        }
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
    Ok(downloads::task(&qb.tasks()?, &st["_upgrades"][k])?.is_some_and(recovery::stopped))
}
