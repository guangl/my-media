//! Catalogue-bound quality checks and recoverable replacements.
use self::transaction::Work;
use crate::discovery::quality_episode;
use crate::{
    Acquisition, Result,
    delivery::{self, identity, probe},
    downloads::{self, Qb, engine},
    entries, feeds, id, merge, model, now, num, project, recovery, releases, remove, rows, s,
    xunlei,
};
use media_organizer_core::disk::delivery as disk;
use regex::Regex;
#[cfg(not(test))]
use rustix::fs::statvfs;
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::HashSet,
    path::{Component, Path, PathBuf},
    sync::Mutex,
};
#[cfg(test)]
use tests::statvfs;

pub(crate) mod cleanup;
pub(crate) mod failover;
pub(crate) mod subtitles;
pub(crate) mod timeline;
mod transaction;

pub fn public(job: &Value) -> Value {
    let mut v = project(
        job,
        &[
            "tag",
            "movieId",
            "at",
            "title",
            "state",
            "progress",
            "speed",
            "version",
            "error",
            "transferDetail",
            "previousTransfer",
        ],
    );
    if job["_expected"].is_string() && job["kind"].is_string() {
        v["downloader"] = json!(engine(job));
    }
    if job["_parkedUntil"].is_number() {
        v["state"] = json!("已暂停，保留进度");
        v["speed"] = json!(0);
    } else if job["_stopping"] == true && job["_xl"].is_null() {
        v["state"] = json!("等待暂停确认");
    } else if job["phase"].is_string() {
        v["state"] = job["phase"].clone()
    }
    v
}
pub fn snapshot(st: &Value, out: &mut Value) {
    let jobs = &st["_upgrades"];
    let queue = &st["_quality"];
    let mut upgrades: Vec<_> = entries(jobs).map(|(_, j)| public(j)).collect();
    for (k, title) in entries(&queue["manual"]).filter(|(k, _)| jobs[*k].is_null()) {
        let state = if queue["later"][k] == true {
            waiting_label(queue, k)
        } else if queue["switch"][k].is_object() {
            "换源重试"
        } else {
            "排队检查"
        };
        upgrades.push(json!({"movieId":k,"title":title,"at":0,"tag":format!("queued-{k}"),"state":state,"progress":0,"speed":0,"version":{"title":""}}))
    }
    // Keep the bulk backlog compact. Only surface its previously visible
    // results and releases which already qualify for a download slot.
    let rechecking: HashSet<&str> = rows(&queue["recheck"]).iter().map(s).collect();
    for (k, _) in entries(&queue["later"]) {
        if rechecking.contains(k.as_str()) && jobs[k].is_null() && queue["manual"][k].is_null() {
            upgrades.push(json!({"movieId":k,"title":queue["titles"][k],"at":0,"tag":format!("queued-{k}"),"state":waiting_label(queue,k),"progress":0,"speed":0,"version":{"title":""}}));
        }
    }
    upgrades.extend(
        rows(&queue["recent"])
            .iter()
            .filter(|x| {
                let k=s(&x["movieId"]);
                jobs[k].is_null() && queue["manual"][k].is_null() && !(rechecking.contains(k) && queue["later"][k]==true)
            })
            .map(|x|{
                let k=s(&x["movieId"]);
                if rechecking.contains(k) {
                    json!({"movieId":k,"title":x["title"],"at":0,"tag":format!("queued-{k}"),"state":"等待复查","progress":0,"speed":0,"version":{"title":""}})
                }else{x.clone()}
            }),
    );
    // Keep monthly failures visible even after a successful manual retry.
    let visible: HashSet<_> = upgrades.iter().map(|j| s(&j["tag"]).to_owned()).collect();
    upgrades.extend(
        rows(&queue["failures"])
            .iter()
            .filter(|j| !visible.contains(s(&j["tag"])))
            .cloned(),
    );
    // Legacy history may have lost the success row. Revisions prove a
    // replacement exists, but cannot establish the ordering of those events.
    for row in &mut upgrades {
        if row["failed"] == true && !rows(&st["_revisions"][s(&row["movieId"])]).is_empty() {
            row["hasRevision"] = json!(true);
        }
    }
    if !upgrades.is_empty() {
        out["upgrades"] = json!(upgrades)
    }
    if queue["month"].is_string() {
        let remaining = rows(&queue["remaining"]);
        let pending = remaining
            .iter()
            .filter(|k| {
                !jobs[s(k)].is_null()
                    || !queue["later"][s(k)].is_null()
                    || queue["switch"][s(k)].is_object()
            })
            .count() as i64;
        out["qualityScan"] = json!({"month":queue["month"],"total":num(&queue["checked"])+remaining.len()as i64,"checked":num(&queue["checked"])+pending,"pending":pending,"upgraded":num(&queue["upgraded"]),"failed":num(&queue["failed"])});
        if let Some(batch) = queue["recheck"].as_array() {
            let pending = batch
                .iter()
                .filter(|id| queue["later"][s(id)] == true || jobs[s(id)].is_object())
                .count();
            out["qualityScan"]["recheckTotal"] = queue["recheckTotal"].clone();
            out["qualityScan"]["recheckRemaining"] = json!(batch.len());
            out["qualityScan"]["recheckPending"] = json!(pending);
        }
    }
}
pub fn update(j: &mut Value, tasks: &[Value]) -> Result<Option<Value>> {
    let t = if j["_xl"].is_object() {
        Some(xunlei::receipt(j)?)
    } else {
        downloads::task(tasks, j)?.cloned()
    };
    if let Some(t) = &t {
        downloads::observe_error(j, t);
        remove(j, "error");
        let (status, speed) = if downloads::completed(t) {
            ("待核验", 0)
        } else if matches!(s(&t["state"]), "error" | "missingFiles") {
            ("异常", num(&t["dlspeed"]))
        } else {
            ("下载中", num(&t["dlspeed"]))
        };
        merge(
            j,
            json!({"state":status,"speed":speed,"progress":t["progress"]}),
        )
    } else {
        merge(j, json!({"state":"等待下载器确认","speed":0}))
    }
    Ok(t)
}
// Only a confirmed pause can release a slot while keeping a resumable receipt.
// Reducing the configured limit never interrupts an existing transfer.
fn vacancies(jobs: &Value) -> usize {
    crate::var("MYMEDIA_QUALITY_DOWNLOADS")
        .parse::<usize>()
        .unwrap_or(10)
        .clamp(1, 16)
        .saturating_sub(
            entries(jobs)
                .filter(|(_, job)| job["_parkedUntil"].is_null())
                .count(),
        )
}

fn open_slots(st: &Value) -> usize {
    vacancies(&st["_upgrades"]).min(recovery::quality_budget(st))
}

pub(crate) const WAIT_FOR_SLOT: &str = "等待下载空位";

// Only a verified, running quality receipt can yield. A manual request for
// higher quality still owns a resumable receipt, unlike a user-paused task.
pub(crate) fn yield_candidate<'a>(
    st: &'a Value,
    tasks: &'a [Value],
) -> Option<(&'a str, &'a Value)> {
    let needed = recovery::shortage(st, tasks, true)?;
    let mut eligible = entries(&st["_upgrades"])
        .filter(|(k, j)| {
            j["movieId"] == k.as_str()
                && model::active(j)
                && j["_xl"].is_null()
                && j["_manual"] != true
                && j["_stopping"] != true
                && j["_resuming"] != true
                && j["_parkedUntil"].is_null()
                && j["_expected"].is_string()
                && model::matches(r"^upgrade-[a-f0-9]{32}$", s(&j["tag"]))
        })
        .filter_map(|(k, j)| Some((k.as_str(), downloads::task(tasks, j).ok()??)))
        .filter(|(_, t)| {
            matches!(
                s(&t["state"]),
                "queuedDL" | "stalledDL" | "metaDL" | "downloading"
            ) && t["force_start"] != true
                && t["progress"]
                    .as_f64()
                    .is_some_and(|p| (0.0..1.0).contains(&p))
        })
        .collect::<Vec<_>>();
    if needed == 0 || eligible.len() < needed {
        return None;
    }
    eligible.sort_by_key(|(_, t)| {
        (
            num(&t["dlspeed"]),
            t["state"] != "queuedDL",
            (t["progress"].as_f64().unwrap_or_default() * 1_000_000.) as u64,
        )
    });
    eligible.into_iter().next()
}

// The caller holds both lanes. A durable resume intent precedes stop, so
// even a crash or lost reply can only lead to polling this same receipt.
// No network operation runs under the state writer.
pub(crate) fn make_room(service: &Acquisition, qb: &Qb, pending: &Value) -> Result<()> {
    let mut tasks = qb.tasks().map_err(|_| WAIT_FOR_SLOT)?;
    loop {
        let current = service.revision();
        let st = &current.data;
        if service.stopping() || st["live"] != true {
            return Err(WAIT_FOR_SLOT);
        }
        if downloads::contains_hash(&tasks, s(&pending["_expected"]))
            || downloads::collides(&st["_upgrades"], pending)
        {
            return Err(downloads::DUPLICATE);
        }
        if recovery::slots(st, &tasks, true) {
            return Ok(());
        }
        let (k, task) = yield_candidate(st, &tasks).ok_or(WAIT_FOR_SLOT)?;
        let job = &st["_upgrades"][k];
        {
            let _writer = service.writer.lock().map_err(|_| "订阅写入不可用")?;
            let mut next = service.read();
            if next["_upgrades"][k] != *job || next["live"] != true {
                return Err(WAIT_FOR_SLOT);
            }
            next["_upgrades"][k]["_resuming"] = json!(true);
            next["_quality"]["retry"][k] = json!(now() + 30);
            service.commit(&next)?;
        }
        let _ = qb.action("stop", task);
        let fresh = qb.tasks().map_err(|_| WAIT_FOR_SLOT)?;
        if !downloads::task(&fresh, job)
            .ok()
            .flatten()
            .is_some_and(recovery::stopped)
        {
            return Err(WAIT_FOR_SLOT);
        }
        {
            let _writer = service.writer.lock().map_err(|_| "订阅写入不可用")?;
            let mut next = service.read();
            let saved = &mut next["_upgrades"][k];
            if saved["tag"] != job["tag"] || saved["_resuming"] != true {
                return Err(WAIT_FOR_SLOT);
            }
            for key in ["_watch", "_slowWatch", "_slowStop"] {
                remove(saved, key);
            }
            merge(
                saved,
                json!({"state":"已暂停，保留进度","speed":0,"_parkedUntil":now()}),
            );
            next["_quality"]["retry"][k] = json!(now());
            service.commit(&next)?;
        }
        tasks = fresh;
    }
}

// Balance the bulk recheck against manual and monthly requests. Either
// group can use every vacant slot if the other has no eligible candidate.
fn waiting(st: &Value) -> Vec<&str> {
    let q = &st["_quality"];
    let jobs = &st["_upgrades"];
    let batch = rows(&q["recheck"]);
    let replay: HashSet<_> = batch.iter().map(s).collect();
    let mut bulk = entries(jobs)
        .filter(|(k, job)| job["_parkedUntil"].is_null() && replay.contains(k.as_str()))
        .count();
    let mut regular = entries(jobs)
        .filter(|(_, job)| job["_parkedUntil"].is_null())
        .count()
        - bulk;
    let time = now();
    let eligible = |k: &&str| {
        !k.is_empty()
            && q["later"][*k] == true
            && jobs[*k].is_null()
            && num(&q["retry"][*k]) <= time
    };
    let mut first = batch.iter().map(s).filter(eligible);
    let mut second = entries(&q["manual"])
        .map(|(k, _)| k.as_str())
        .chain(rows(&q["remaining"]).iter().map(s))
        .filter(|k| !replay.contains(k))
        .filter(eligible);
    let mut seen = HashSet::new();
    let mut order = Vec::new();
    loop {
        let next = if bulk <= regular {
            first.next().or_else(|| second.next())
        } else {
            second.next().or_else(|| first.next())
        };
        let Some(k) = next else { break };
        if seen.insert(k) {
            order.push(k);
            if replay.contains(k) {
                bulk += 1;
            } else {
                regular += 1;
            }
        }
    }
    order
}

fn selection_due(job: &Value, retry: &Value) -> bool {
    job["_xl"].is_null()
        && job["_selectFeature"].is_object()
        && job["_manual"] != true
        && job["_parkedUntil"].is_null()
        && num(retry) <= num(&job["at"])
}

fn deadline_due(job: &Value, time: i64) -> bool {
    let watch = &job["_watch"];
    watch["since"].is_number()
        && num(&watch["window"]) > 0
        && num(&watch["since"]).saturating_add(num(&watch["window"])) <= time
}

fn due_job<'a>(jobs: &'a Value, q: &Value, open: usize, time: i64) -> Option<&'a str> {
    entries(jobs)
        .filter(|(k, job)| {
            num(&q["retry"][*k]) <= time
                && (job["_parkedUntil"].is_null() || open > 0 && num(&job["_parkedUntil"]) <= time)
        })
        .min_by_key(|(k, job)| {
            let retry = &q["retry"][*k];
            let starting = selection_due(job, retry)
                || job["_xl"].is_null()
                    && !job["_watch"].is_object()
                    && job["progress"].as_f64() == Some(0.)
                    && num(&job["speed"]) == 0
                    && (0..60).contains(&(time - num(&job["at"])));
            (
                job["_stopping"] != true,
                !deadline_due(job, time),
                job["_resuming"] != true,
                !starting,
                num(retry),
            )
        })
        .map(|(k, _)| k.as_str())
}

fn plan(st: &mut Value, b: &Value) -> Result<Value> {
    if st["live"] != true {
        return Ok(json!({}));
    }
    let jobs = st["_upgrades"].clone();
    let open = open_slots(st);
    let q = &mut st["_quality"];
    if !s(&b["month"]).is_empty() && b["month"] != q["month"] {
        if b.get("ids").is_none() {
            return Ok(json!({"due":true}));
        }
        let mut ids = vec![];
        for item in b["ids"].as_array().ok_or("无效队列")? {
            if item.is_string() && !ids.contains(item) {
                ids.push(item.clone())
            }
        }
        merge(
            q,
            json!({"month":b["month"],"remaining":ids,"checked":0,"upgraded":0,"failed":0,"later":{},"failures":[]}),
        )
    }
    if q["month"].is_string() && q["failures"].is_null() {
        failover::retain_legacy(q);
    }
    let time = now();
    if let Some(k) = due_job(&jobs, q, open, time) {
        return Ok(json!({"itemId":k}));
    }
    if b["transfers"] == true {
        return Ok(json!({}));
    }
    // Prioritise explicit requests and ready transfers. A small set of
    // previously observed misses may be placed at the head of a bulk replay.
    let batch = rows(&q["recheck"]);
    let first =
        3usize.saturating_sub((num(&q["recheckTotal"]) as usize).saturating_sub(batch.len()));
    for k in batch
        .iter()
        .take(first)
        .map(s)
        .chain(
            entries(&q["manual"])
                .chain(entries(&q["later"]))
                .map(|(k, _)| k.as_str()),
        )
        .chain(batch.iter().skip(first).map(s))
        .chain(rows(&q["remaining"]).iter().map(s))
    {
        if jobs[k].is_null()
            && (open > 0 || q["later"][k].is_null())
            && num(&q["retry"][k]) <= now()
        {
            return Ok(json!({"itemId":k}));
        }
    }
    Ok(json!({}))
}
fn finish(st: &mut Value, k: &str, reason: &str, changed: bool) -> Value {
    let job = st["_upgrades"][k].clone();
    if !changed
        && (reason.starts_with("下载")
            || reason.starts_with("核验未通过")
            || reason == "资源检查失败")
        && failover::restore(st, k)
    {
        return json!({"waiting":true});
    }
    failover::discard_standby(st, k);
    if changed {
        failover::confirmed(&mut st["_quality"], &job);
    }
    remove(&mut st["_upgrades"], k);
    let q = &mut st["_quality"];
    if q["rejected"][k].is_object() {
        remove(&mut q["rejected"][k], "retrySince");
    }
    let failed = !changed && reason != "未找到更优版本";
    let monthly = rows(&q["remaining"]).contains(&json!(k));
    let replay = rows(&q["recheck"]).contains(&json!(k));
    if replay {
        q["recheck"].as_array_mut().unwrap().retain(|id| id != k);
    }
    if !changed && !failed {
        q["unchanged"][k] = json!({"at":now(),"detail":q["explanation"][k]});
    } else if q["unchanged"].is_object() {
        remove(&mut q["unchanged"], k);
    }
    let active = if q["owner"] == k { s(&q["active"]) } else { "" };
    let title = crate::catalog::first(&[
        &q["manual"][k],
        &job["title"],
        &q["titles"][k],
        &json!(active),
    ])
    .to_string();
    if q["manual"][k].is_string()
        || job.is_object()
        || changed
        || monthly && (failed || q["explanation"][k].is_string())
        || replay
    {
        let mut recent = rows(&q["recent"]).to_vec();
        recent.retain(|x| x["movieId"] != k);
        let release = crate::catalog::first(&[
            &job["version"]["title"],
            &q["switch"][k]["release"],
            if q["owner"] == k {
                &q["release"]
            } else {
                &Value::Null
            },
        ]);
        let mut row = json!({"movieId":k,"title":if title.is_empty(){format!("媒体条目 {k}")}else{title},
            "tag":format!("result-{k}"),"at":now(),"state":reason,"progress":i64::from(changed),"speed":0,
            "version":{"title":release},"failed":failed});
        let last = &q["switch"][k];
        if job.is_object() {
            if job["_stopping"] == true {
                row["stoppedAt"] = json!(now());
            }
            row["submittedAt"] = job["at"].clone();
            row["downloader"] = json!(engine(&job));
        } else if last.is_object() {
            row["submittedAt"] = last["submittedAt"].clone();
            row["downloader"] = last["downloader"].clone();
            row["stoppedAt"] = last["stoppedAt"].clone();
        }
        let transfer = if job.is_object() { &job } else { last };
        merge(
            &mut row,
            project(transfer, &["transferDetail", "previousTransfer"]),
        );
        if !failed && !changed && q["explanation"][k].is_string() {
            row["comparison"] = q["explanation"][k].clone();
        }
        if q["errors"][k].is_string() {
            row["error"] = q["errors"][k].clone();
        }
        // A fresh check can outlive the 50 recent rows. Keep its outcome
        // alongside older failures without changing their state or timestamp.
        for earlier in q["failures"]
            .as_array_mut()
            .into_iter()
            .flatten()
            .filter(|v| v["movieId"] == k)
        {
            earlier["laterState"] = json!(reason);
        }
        if failed && q["month"].is_string() {
            row["tag"] = json!(format!("result-{k}-{}", id()));
            row["monthly"] = json!(monthly);
            if !q["failures"].is_array() {
                q["failures"] = json!([]);
            }
            q["failures"].as_array_mut().unwrap().push(row.clone());
        }
        recent.insert(0, row);
        recent.truncate(50);
        q["recent"] = json!(recent)
    }
    for field in [
        "later",
        "manual",
        "retry",
        "switch",
        "bindRetries",
        "titles",
        "errors",
        "explanation",
    ] {
        if q[field].is_object() {
            remove(&mut q[field], k)
        }
    }
    if monthly {
        q["remaining"].as_array_mut().unwrap().retain(|x| x != k);
        q["checked"] = json!(num(&q["checked"]) + 1);
        if changed {
            q["upgraded"] = json!(num(&q["upgraded"]) + 1)
        } else if reason != "未找到更优版本" {
            q["failed"] = json!(num(&q["failed"]) + 1)
        }
    }
    if q["owner"] == k {
        for field in ["owner", "active", "release"] {
            remove(q, field)
        }
    }
    json!({"changed":changed,"reason":reason})
}
fn library_kind(item: &Value) -> &'static str {
    match s(&item["kind"]) {
        "anime" => "anime",
        "av" => "av",
        _ if !s(&item["episode"]).is_empty() => "series",
        _ => "movie",
    }
}
fn target(item: &Value) -> Result<(PathBuf, Value, Value)> {
    let err = "电影文件已变动或挂载不一致，请刷新媒体库";
    let relative = Path::new(s(&item["relative"]));
    if !delivery::video(relative)
        || !relative
            .components()
            .all(|x| matches!(x, Component::Normal(_)))
    {
        return Err("电影路径无效");
    }
    let kind = library_kind(item);
    let p = delivery::root(kind)?.join(relative);
    let fp = s(&item["fingerprint"])
        .split(':')
        .take(5)
        .map(str::parse::<u64>)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| err)?;
    let fingerprint = identity(&p)?;
    if fp.len() != 5
        || fingerprint
            != json!([
                fp[0],
                fp[1],
                fp[2],
                fp[3].saturating_mul(1_000_000_000).saturating_add(fp[4])
            ])
    {
        return Err(err);
    }
    let mut row = project(item, &["title", "originalTitle", "ref"]);
    row["kind"] = json!(kind);
    row["year"] = json!(
        s(&item["year"])
            .parse::<i64>()
            .unwrap_or(num(&item["year"]))
    );
    row["season"] = json!(s(&item["season"]).parse::<i64>().unwrap_or(1));
    // The library decides the filesystem root. The reference decides which
    // index and episode matcher to use, independently of that mount.
    let season = row["season"].clone();
    let mut show = if kind == "anime" && s(&item["ref"]).starts_with("bangumi:") {
        row["bgm"] = json!(
            s(&item["ref"])
                .strip_prefix("bangumi:")
                .and_then(|n| n.parse::<i64>().ok())
                .ok_or("缺少作品编号")?
        );
        model::build(&row, false, false)?
    } else {
        if kind == "anime" {
            row["kind"] = json!("series");
            // Model creation validates regular subscription seasons. Catalogue
            // specials must still be matched strictly as S00, never as S01.
            if season == 0 {
                remove(&mut row, "season");
            }
        }
        model::build(&row, false, true)?
    };
    show["season"] = season;
    Ok((p, fingerprint, show))
}
fn describe(r: &Value, current: &Value, source: &str) -> Value {
    let title = s(&r["title"]);
    let pick = |options: &[(&'static str, &str)]| {
        options
            .iter()
            .find(|(_, pattern)| model::matches(pattern, title))
            .map_or("", |x| x.0)
    };
    let words = |pattern: &str| {
        Regex::new(pattern)
            .unwrap()
            .find_iter(title)
            .map(|x| x.as_str().to_uppercase())
            .collect::<Vec<_>>()
            .join(" / ")
    };
    let size = num(&r["size"]);
    let seeds = r["seeders"]
        .as_u64()
        .or_else(|| s(&r["seeders"]).trim().parse::<u32>().ok().map(u64::from));
    json!({"title":title,"source":source,"size":size,"seeders":seeds,"height":releases::height(title),"bitrate":(size as f64*8./current["duration"].as_f64().unwrap_or(1.)).round()as i64,
        "medium":pick(&[("BDRemux","(?i)remux"),("蓝光","(?i)blu.?ray|bdrip|蓝光"),("WEB-DL","(?i)web.?dl"),("WEBRip","(?i)webrip")]),
        "codec":pick(&[("HEVC","(?i)hevc|[hx].?265"),("AVC","(?i)avc|[hx].?264"),("AV1","(?i)av1")]),
        "color":pick(&[("杜比视界","(?i)dolby.?vision|DV"),("HDR","(?i)HDR|HLG"),("SDR","(?i)SDR")]),
        "depth":pick(&[("10 bit","(?i)10.?bit|hi10p"),("8 bit","(?i)8.?bit")]),
        "audio":words("(?i)truehd|atmos|flac|e-?ac-?3|ac-?3|aac|opus|dts(?:-hd)?"),"subtitles":words("(?i)简中?|繁中?|簡中?|chs|cht|内封|内嵌|中字")})
}
fn codec(v: &Value) -> &str {
    match s(&v["codec"]) {
        "H264" => "AVC",
        "H265" => "HEVC",
        other => other,
    }
}

// Use the same thresholds for the advertised size and the measured total bitrate.
fn improves(old: &Value, new: &Value, medium: &Value, metric: &str) -> bool {
    let before = num(&old[metric]) as i128;
    let after = num(&new[metric]) as i128;
    if num(&new["height"]) > num(&old["height"]) {
        return after >= before || metric == "size" && after == 0;
    }
    if new["height"] != old["height"] || before <= 0 || after < before {
        return false;
    }
    let same = !codec(old).is_empty() && codec(old) == codec(new);
    // A change of codec alone proves nothing. Require a second signal
    // (source or precision), and never spend a lower bitrate on this path.
    let efficient = matches!(
        (codec(old), codec(new)),
        ("AVC", "HEVC" | "AV1") | ("HEVC", "AV1")
    );
    let depth_gain = matches!(s(&old["depth"]), "8 bit" | "yuv420p" | "yuvj420p")
        && matches!(s(&new["depth"]), "10 bit" | "12 bit");
    (after * 100 >= before * 135 && (medium == "BDRemux" || same))
        || (same || efficient) && depth_gain
        || efficient && (medium == "蓝光" || medium == "WEB-DL") && after * 100 >= before * 115
}

fn safe(old: &Value, new: &Value, j: &Value, automatic: bool) -> Result<()> {
    let duration = old["duration"].as_f64().unwrap_or_default();
    if num(&new["width"]) < num(&old["width"]) || num(&new["height"]) < num(&old["height"]) {
        return Err("分辨率降低，已保留原版");
    }
    if (duration - new["duration"].as_f64().unwrap_or_default()).abs() > (duration * 0.01).min(60.0)
        && !(automatic && new["_verifiedEdit"] == true)
        && !(automatic
            && new["_verifiedExtension"] == true
            && new["duration"].as_f64().unwrap_or_default() > duration)
    {
        return Err("时长差异过大，已保留原版");
    }
    if automatic {
        let hdr = |v: &Value| matches!(s(&v["color"]), "HLG" | "HDR PQ");
        if hdr(old) && !hdr(new) {
            return Err("动态范围降级，保留原版");
        }
        if matches!(s(&old["depth"]), "10 bit" | "12 bit")
            && matches!(s(&new["depth"]), "8 bit" | "yuv420p" | "yuvj420p")
        {
            return Err("视频位深降低，保留原版");
        }
        if num(&new["channels"]) < num(&old["channels"]) {
            return Err("音轨声道数减少，保留原版");
        }
        if rows(&old["languages"])
            .iter()
            .any(|x| x != "und" && !rows(&new["languages"]).contains(x))
        {
            return Err(if rows(&new["languages"]).contains(&json!("und")) {
                "新版音轨缺少语言标签，无法确认原配音，保留原版"
            } else {
                "新版缺少原有语言的音轨，保留原版"
            });
        }
        if num(&new["audioCount"]) < num(&old["audioCount"]) || lossless(old) && !lossless(new) {
            return Err("音轨减少或无损音频降级，保留原版");
        }
        if !improves(old, new, &j["version"]["medium"], "bitrate") {
            return Err(if num(&new["height"]) > num(&old["height"]) {
                "高分辨率版本实测总码率降低，保留原版"
            } else {
                "实测未确认画质提升，保留原版"
            });
        }
    }
    Ok(())
}
fn record(st: &mut Value, k: &str, prior: &Value, new: Value, tag: &str, saved: Option<&Value>) {
    for (_, episodes) in st["history"].as_object_mut().unwrap() {
        if let Some(map) = episodes.as_object_mut() {
            for r in map.values_mut() {
                if r["device"] == prior[0] && rows(&r["identity"]) == &rows(prior)[1..] {
                    r["device"] = new[0].clone();
                    r["identity"] = json!(&rows(&new)[1..])
                }
            }
        }
    }
    failover::discard_standby(st, k);
    let mut revisions = rows(&st["_revisions"][k]).to_vec();
    if let Some(saved) = saved {
        revisions.push(json!({"original":saved,"current":new,"tag":tag}));
        remove(&mut st["_upgrades"], k)
    } else if let Some(restored) = revisions.pop()
        && let Some(previous) = revisions.last_mut()
        && previous["current"] == restored["original"]
    {
        // Restoration stages a fresh inode. Keep the verified older link usable.
        previous["current"] = new;
    }
    st["_revisions"][k] = json!(revisions)
}
fn lossless(v: &Value) -> bool {
    s(&v["audio"])
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| matches!(word, "FLAC" | "TRUEHD" | "ALAC"))
}

fn priority(v: &Value, activity: i64) -> (bool, i64, bool, bool, bool) {
    (
        activity != 0,
        num(&v["height"]),
        v["medium"] == "BDRemux",
        v["medium"] == "蓝光",
        activity == 2 || num(&v["seeders"]) > 0,
    )
}

fn best_version<'a>(options: &'a [Value], current: &Value) -> Option<&'a Value> {
    let time = now();
    options
        .iter()
        .filter(|v| {
            v["seeders"] != 0
                && !(lossless(current) && !s(&v["audio"]).is_empty() && !lossless(v))
                && !(matches!(s(&current["color"]), "HLG" | "HDR PQ") && v["color"] == "SDR")
                && !(matches!(s(&current["depth"]), "10 bit" | "12 bit") && v["depth"] == "8 bit")
                && improves(current, v, &v["medium"], "size")
        })
        .max_by_key(|v| {
            (
                num(&v["_retryAt"]) <= time,
                priority(v, v["_activity"].as_i64().unwrap_or(1)),
                !s(&v["subtitles"]).is_empty(),
                num(&v["seeders"]).min(10),
                num(&v["_published"]),
                num(&v["bitrate"]),
            )
        })
}

pub(crate) fn check_space(folder: &Path, size: u64) -> Result<()> {
    let d = statvfs(folder).map_err(|_| "无法读取磁盘信息")?;
    if size == 0
        || d.f_bavail * d.f_frsize
            < size
                .saturating_mul(2)
                .saturating_add((100 << 30).min(d.f_blocks * d.f_frsize / 10))
    {
        return Err("预留空间不足或大小未知");
    }
    Ok(())
}

pub(crate) const RESERVED: &str = "其他画质下载已预留空间，等待空位";

// On the NAS the staging and library mounts can share a filesystem. Keep
// room for both a candidate and its remux, including unfinished transfers.
pub(crate) fn reserve_space(folder: &Path, jobs: &Value, size: u64) -> Result<()> {
    check_space(folder, size)?;
    let total = entries(jobs).fold(size, |sum, (_, job)| {
        sum.saturating_add(job["version"]["size"].as_u64().unwrap_or(0))
    });
    if total > size && check_space(folder, total).is_err() {
        return Err(RESERVED);
    }
    Ok(())
}

fn verify_replacement(op: &str, j: &Value, src: &Path, checked: &Value) -> Result<()> {
    let automatic = op == "advance";
    if !automatic && (op != "replace" || j["checked"] != *checked) || identity(src)? != *checked {
        return Err("请先核验新文件并确认替换");
    }
    Ok(())
}

fn cache_choices(service: &Acquisition, records: Vec<(String, Value)>) {
    let mut cache = service.choices.lock().unwrap();
    let map = cache.as_object_mut().unwrap();
    let timestamp = now();
    map.retain(|_, v| num(&v["until"]) > timestamp);
    // Make space for the whole response before inserting its random choice IDs.
    let excess = (map.len() + records.len()).saturating_sub(1000);
    if excess > 0 {
        let mut expiry: Vec<_> = map
            .iter()
            .map(|(key, v)| (num(&v["until"]), key.clone()))
            .collect();
        expiry.sort_unstable();
        for (_, key) in expiry.into_iter().take(excess) {
            map.remove(&key);
        }
    }
    map.extend(records);
}

// Catalogue identity and the download's episode coordinates are distinct.
// A season may have split into several Bangumi subjects with local numbering.
fn linked_anime(item: &Value) -> Option<Value> {
    if item["kind"] != "anime"
        || !s(&item["ref"]).starts_with("tmdb:")
        || num(&item["qualityBgm"]) <= 0
        || !(1..=9999).contains(&num(&item["qualityNumber"]))
        || s(&item["season"]).parse::<u32>().ok()? == 0
    {
        return None;
    }
    let title = crate::catalog::first(&[&item["qualityTitle"], &item["title"]]);
    let original = crate::catalog::first(&[&item["qualityOriginal"], &item["originalTitle"]]);
    let mut show = model::build(
        &json!({"kind":"anime","bgm":item["qualityBgm"],"title":title,"originalTitle":original}),
        false,
        false,
    )
    .ok()?;
    show["season"] = json!(s(&item["season"]).parse::<i64>().ok()?);
    show["_qualitySplit"] =
        json!(num(&item["qualitySeason"]) > 0 && item["qualitySeason"] != show["season"]);
    Some(show)
}

// A matched pack must contain exactly one of the two known coordinates.
// Never infer an offset from a title, a group or a partially populated feed.
fn linked_target(item: &Value, release: &Value) -> Option<(i64, i64)> {
    let local = s(&item["episode"]).parse::<i64>().ok()?;
    let season = s(&item["season"]).parse::<i64>().ok()?;
    let absolute = num(&item["qualityNumber"]);
    let mapped = num(&item["qualitySeason"]);
    let range = s(&release["episodeRange"]);
    let span = if range.is_empty() {
        let ep = num(&release["ep"]);
        ep..=ep
    } else {
        let (a, b) = range.split_once('-')?;
        a.parse::<i64>().ok()?..=b.parse::<i64>().ok()?
    };
    let target = match (
        span.contains(&absolute),
        item["qualityLocal"] == true && span.contains(&local),
    ) {
        (true, false) => absolute,
        (false, true) => local,
        _ => return None,
    };
    let (expected, episode) = if target == absolute && mapped > 0 {
        (mapped, absolute)
    } else {
        (season, target)
    };
    if let Some((stated, n)) = releases::episode(s(&release["title"]))
        && (stated != expected || range.is_empty() && n != episode)
    {
        return None;
    }
    Some((expected, episode))
}

pub(crate) type FeedCache = Mutex<Option<(i64, Vec<Value>)>>;

// Adjacent episodes share a public feed. Never reuse personal, failed or
// incomplete lookups. The selected episode and its file are resolved afresh.
fn public_feed(service: &Acquisition, show: &Value) -> (Vec<Value>, Vec<String>) {
    let id = num(&show["bgm"]);
    if id <= 0 {
        return feeds::releases(service, show);
    }
    // Share an in-flight fetch only within a subject. No global lock is
    // held during network calls, including when a feed is unavailable.
    let slot = {
        let mut feeds = service.quality_feeds.lock().unwrap();
        if feeds.len() >= 8 && !feeds.contains_key(&id) {
            feeds.pop_first();
        }
        feeds.entry(id).or_default().clone()
    };
    let mut cache = slot.lock().unwrap();
    if let Some((until, list)) = &*cache
        && *until > now()
    {
        return (list.clone(), vec![]);
    }
    let result = feeds::releases(service, show);
    if result.1.is_empty() && !result.0.is_empty() && result.0.len() <= 1500 {
        *cache = Some((now() + 900, result.0.clone()));
    }
    result
}

fn candidates(
    service: &Acquisition,
    st: &Value,
    item: &Value,
    show: &mut Value,
    n: i64,
) -> (Vec<Value>, Vec<String>) {
    if show["kind"] == "anime" {
        return feeds::releases(service, show);
    }
    let mut list = vec![];
    let mut errors = vec![];
    if let Some(anime) = linked_anime(item) {
        let (mut extra, issues) = public_feed(service, &anime);
        for r in &mut extra {
            r["_linked"] = json!(true);
        }
        list.extend(extra);
        errors.extend(
            issues
                .into_iter()
                .map(|e| e.replacen("来源 1 · ", "AniBT 列表 · ", 1)),
        );
        show["_qualityBgm"] = item["qualityBgm"].clone();
        show["qualityTitle"] = anime["title"].clone();
        show["qualityOriginal"] = anime["originalTitle"].clone();
    }
    if show["kind"] == "series" {
        show["_qualityEpisode"] = json!(n);
    }
    match crate::search(st, show) {
        Ok(items) => list.extend(items),
        Err(reason)
            if reason.starts_with("合集清单")
                || reason.starts_with("来源")
                || reason == "无法解析来源" =>
        {
            errors.push(format!("iTorrents · {reason}"))
        }
        Err(reason) => errors.push(reason.to_owned()),
    }
    (list, errors)
}

fn explain(
    options: &[Value],
    current: &Value,
    found: usize,
    excluded: usize,
    unresolved: usize,
) -> String {
    if options.is_empty() {
        return if excluded > 0 {
            format!("已排除 {excluded} 个曾失败的版本")
        } else if unresolved > 0 {
            format!("{unresolved} 个合集无法唯一定位本集")
        } else if found == 0 {
            "检索源未返回可识别的资源".to_owned()
        } else {
            format!("检索到 {found} 条，未匹配到本集正片")
        };
    }
    let mut reasons = Vec::new();
    for v in options {
        let reason = if v["seeders"] == 0 {
            "无做种"
        } else if num(&v["height"]) == 0 {
            "缺少分辨率"
        } else if num(&v["height"]) < num(&current["height"]) {
            "分辨率偏低"
        } else if lossless(current) && !s(&v["audio"]).is_empty() && !lossless(v) {
            "无损音轨可能降级"
        } else if matches!(s(&current["color"]), "HLG" | "HDR PQ") && v["color"] == "SDR" {
            "动态范围降低"
        } else if matches!(s(&current["depth"]), "10 bit" | "12 bit") && v["depth"] == "8 bit" {
            "视频位深降低"
        } else if num(&v["size"]) <= 0 {
            "缺少单集大小"
        } else if codec(v) != codec(current) {
            "转码收益不明确"
        } else {
            "预估码率提升不足"
        };
        if !reasons.contains(&reason) {
            reasons.push(reason)
        }
    }
    format!("匹配 {} 个版本，{}", options.len(), reasons.join("、"))
}

struct Versions {
    options: Vec<Value>,
    records: Vec<(String, Value)>,
    errors: Vec<String>,
    found: usize,
    excluded: usize,
    unresolved: usize,
}

fn versions(
    service: &Acquisition,
    st: &Value,
    item: &Value,
    mut show: Value,
    current: &Value,
    prior: &Value,
    automatic: bool,
) -> Versions {
    let k = s(&item["itemId"]);
    let history = &st["_quality"]["rejected"][k];
    let n = s(&item["episode"]).parse::<i64>().unwrap_or(1);
    let (list, mut errors) = candidates(service, st, item, &mut show, n);
    let mut urls = HashSet::new();
    let found = list.len();
    let (mut excluded, mut unresolved) = (0, 0);
    let mut options = vec![];
    let mut records = vec![];
    let until = now() + 900;
    let availability = failover::Availability::for_work(st, k, now(), &item["ref"]);
    for r in list {
        let linked = r["_linked"] == true;
        let anime = linked || show["kind"] == "anime";
        let (season, episode) = if linked {
            let Some(pair) = linked_target(item, &r) else {
                continue;
            };
            pair
        } else {
            (num(&show["season"]), n)
        };
        let mut matcher = show.clone();
        if anime
            && !s(&r["episodeRange"]).is_empty()
            && let Some((start, end)) = s(&r["episodeRange"]).split_once('-')
            && let (Ok(start), Ok(end)) = (start.parse::<i64>(), end.parse::<i64>())
            && !(start..=end).contains(&episode)
        {
            continue;
        }
        if r["matchName"].is_string() {
            matcher["_english"] = r["matchName"].clone();
        }
        if (if anime {
            (num(&r["ep"]) != episode && s(&r["episodeRange"]).is_empty())
                || releases::episode(s(&r["title"])).is_some_and(|(stated, _)| stated != season)
        } else if r["episodeFile"].is_object() {
            r["episodeFile"]["episode"] != n || r["episodeFile"]["season"] != show["season"]
        } else {
            releases::number(&matcher, s(&r["title"])) != Some(n)
        }) || model::matches(
            "(?i)upscale|esrgan|extended|director.s.cut|补帧|插帧|画质增强|删减|加长|剪辑",
            s(&r["title"]),
        ) {
            continue;
        }
        let source = if s(&r["url"]).starts_with("https://mikanani.me/") {
            "蜜柑"
        } else if anime {
            "AniBT"
        } else {
            releases::INDEX
        };
        let r = if anime {
            match quality_episode(r, season, episode) {
                Ok(Some(release)) => release,
                Ok(None) => {
                    unresolved += 1;
                    continue;
                }
                Err(error) => {
                    errors.push(format!("{source} 合集清单 · {error}"));
                    continue;
                }
            }
        } else {
            r
        };
        if !s(&r["url"]).is_empty() && !urls.insert(s(&r["url"]).to_owned()) {
            continue;
        }
        let mut version = describe(&r, current, source);
        if show["kind"] == "av" {
            version["title"] = json!(format!("私密视频 {}p", version["height"]));
        }
        let digest = failover::Availability::digest(&r).unwrap_or_default();
        let rank = availability.rank(history, &version, &digest);
        if rank < 0
            || failover::excluded(history, prior, &item["ref"], s(&version["title"]), &digest)
        {
            excluded += 1;
            continue;
        }
        let choice = id();
        records.push((choice.clone(),json!({"until":until,"movie":item,"url":r["url"],"version":version,"english":matcher["_english"],"linked":linked,"season":season,"episode":episode,"episodeFile":r["episodeFile"]})));
        if automatic {
            version["_activity"] = json!(rank);
            version["_retryAt"] = json!(availability.retry_at(&digest));
            version["_published"] = r["published"].clone();
        }
        version["choice"] = json!(choice);
        options.push(version);
        if !automatic && options.len() >= 150 {
            break;
        }
    }

    Versions {
        options,
        records,
        errors,
        found,
        excluded,
        unresolved,
    }
}

fn checked_sources(
    options: &[Value],
    mut errors: Vec<String>,
    mut detail: String,
) -> (Vec<String>, String) {
    if !options.is_empty() && !errors.is_empty() {
        errors.sort();
        errors.dedup();
        detail.push_str("。部分来源检查失败 · ");
        detail.push_str(&errors.join(" · "));
        errors.clear();
    }
    (errors, detail)
}

fn unmatched(st: &mut Value, k: &str, mut errors: Vec<String>, explanation: String) -> Value {
    if failover::restore(st, k) {
        return json!({"waiting":true});
    }
    let previous = s(&st["_quality"]["switch"][k]["reason"]).to_owned();
    let reason = match (errors.is_empty(), previous.is_empty()) {
        (true, true) => "未找到更优版本".to_owned(),
        (false, true) => "资源检查失败".to_owned(),
        (true, false) => format!("{previous}，没有其他合格版本"),
        (false, false) => format!("{previous}，换源检索失败"),
    };
    if !errors.is_empty() {
        errors.sort();
        errors.dedup();
        st["_quality"]["errors"][k] = json!(errors.join(" · "));
    }
    if reason == "未找到更优版本" {
        st["_quality"]["explanation"][k] = json!(explanation);
    }
    finish(st, k, &reason, false)
}

fn scheduled(st: &Value, k: &str) -> bool {
    let q = &st["_quality"];
    st["live"] == true
        && !k.is_empty()
        && st["_upgrades"][k].is_null()
        && num(&q["retry"][k]) <= now()
        && (q["manual"][k].is_string()
            || rows(&q["recheck"])
                .iter()
                .chain(rows(&q["remaining"]))
                .any(|id| id == k))
}

fn fresh(choices: &[Value]) -> bool {
    choices
        .first()
        .is_some_and(|choice| num(&choice["until"]) > now())
}

fn cool(st: &mut Value, k: &str, until: i64) {
    let q = &mut st["_quality"];
    q["later"][k] = json!(true);
    q["retry"][k] = json!(until);
    q["explanation"][k] = json!(failover::COOLING);
}

fn waiting_label(q: &Value, k: &str) -> &'static str {
    if q["explanation"][k] == failover::COOLING && num(&q["retry"][k]) > now() {
        failover::COOLING
    } else {
        "等待下载位"
    }
}

enum Check {
    Cooling(i64),
    Ready(Vec<Value>),
    Unmatched(Vec<String>, String),
    Replaced,
}

fn collect_choices(
    options: &mut Vec<Value>,
    records: &[(String, Value)],
    current: &Value,
) -> (Vec<Value>, i64) {
    let mut choices = Vec::new();
    let mut retry = i64::MAX;
    let mut seen = HashSet::new();
    while let Some(best) = best_version(options, current) {
        if num(&best["_retryAt"]) > now() {
            retry = retry.min(num(&best["_retryAt"]));
            let key = best["choice"].clone();
            options.retain(|v| v["choice"] != key);
            continue;
        }
        let key = s(&best["choice"]).to_owned();
        if let Some((_, record)) = records.iter().find(|(id, _)| id == &key)
            && failover::Availability::digest(record).is_none_or(|hash| seen.insert(hash))
        {
            choices.push(record.clone());
        }
        if choices.len() == 4 {
            break;
        }
        options.retain(|v| v["choice"] != key);
    }
    (choices, retry)
}

fn inspect(service: &Acquisition, st: &Value, item: &Value) -> Result<Check> {
    let (path, prior, show) = target(item)?;
    let k = s(&item["itemId"]);
    let q = &st["_quality"];
    let history = &q["rejected"][k];
    if q["standby"][k].is_object()
        && (q["standby"][k]["original"] != prior || q["standby"][k]["ref"] != item["ref"])
        || q["switch"][k].is_object()
            && (history["original"] != prior || history["ref"] != item["ref"])
    {
        return Ok(Check::Replaced);
    }
    delivery::guard(library_kind(item))?;
    let current = probe(&path)?;
    let Versions {
        mut options,
        records,
        errors,
        found,
        excluded,
        unresolved,
    } = versions(service, st, item, show, &current, &prior, true);
    let (choices, retry) = collect_choices(&mut options, &records, &current);
    if choices.is_empty() && retry != i64::MAX {
        return Ok(Check::Cooling(retry));
    }
    if choices.is_empty() {
        let (errors, detail) = checked_sources(
            &options,
            errors,
            explain(&options, &current, found, excluded, unresolved),
        );
        Ok(Check::Unmatched(errors, detail))
    } else {
        Ok(Check::Ready(choices))
    }
}

impl Acquisition {
    /// Only the host's single review coordinator allocates these slots. IDs in
    /// flight remain in the durable queue until the latest revision is updated.
    pub fn quality_checks(&self, busy: &HashSet<String>, limit: usize, turn: usize) -> Vec<String> {
        let rev = self.revision();
        let st = &rev.data;
        if self.stopping() || self.preview || st["live"] != true || limit == 0 {
            return vec![];
        }
        let q = &st["_quality"];
        let mut result = Vec::new();
        let mut selected = HashSet::new();
        let time = now();
        let eligible = |k: &str| {
            !busy.contains(k) && st["_upgrades"][k].is_null() && num(&q["retry"][k]) <= time
        };
        // Refresh expiring offers concurrently, bounded by pending starts.
        // A warm cache or a busy reviewer already accounts for that slot.
        let open = open_slots(st);
        if open > 0 {
            let order = waiting(st);
            let offers = self.quality_ready.lock().unwrap();
            let needs_refresh = |k: &&str| {
                !busy.contains(*k) && !offers.get(*k).is_some_and(|choices| fresh(choices))
            };
            let pending = order.iter().copied().filter(|k| !needs_refresh(k)).count();
            let refresh = open
                .saturating_sub(pending)
                .min(limit.saturating_sub(1).max(1));
            for k in order.into_iter().filter(needs_refresh).take(refresh) {
                result.push(k.to_owned());
                selected.insert(k);
            }
        }
        let mut manual = entries(&q["manual"]).map(|(k, _)| k.as_str());
        let mut batch = rows(&q["recheck"]).iter().map(s);
        let mut month = rows(&q["remaining"]).iter().map(s);
        while result.len() < limit {
            let k = match (turn + result.len()) % 4 {
                0 => manual
                    .next()
                    .or_else(|| batch.next())
                    .or_else(|| month.next()),
                1 => month
                    .next()
                    .or_else(|| batch.next())
                    .or_else(|| manual.next()),
                _ => batch
                    .next()
                    .or_else(|| manual.next())
                    .or_else(|| month.next()),
            };
            let Some(k) = k else { break };
            if !k.is_empty() && q["later"][k].is_null() && eligible(k) && selected.insert(k) {
                result.push(k.to_owned());
            }
        }
        // Only spend idle review capacity on a standby offer.
        if open == 0 && result.is_empty() && busy.is_empty() {
            let order = waiting(st);
            let offers = self.quality_ready.lock().unwrap();
            if !order
                .iter()
                .any(|k| offers.get(*k).is_some_and(|choices| fresh(choices)))
                && let Some(k) = order.first()
            {
                result.push((*k).to_owned());
            }
        }
        result
    }

    fn ready_transfer(&self, st: &Value) -> Option<String> {
        let order = waiting(st);
        let offers = self.quality_ready.lock().unwrap();
        order
            .into_iter()
            .find(|k| offers.get(*k).is_some_and(|choices| fresh(choices)))
            .map(str::to_owned)
    }

    /// Probing, index requests and manifest verification run without the state
    /// writer. No downloader calls or file changes are permitted in this stage.
    pub fn check_quality(&self, item: &Value) -> Result<()> {
        let k = s(&item["itemId"]);
        let before = self.revision();
        if self.preview
            || self.stopping()
            || !scheduled(&before.data, k)
            || crate::migration::legacy(item)
        {
            return Ok(());
        }
        let result = inspect(self, &before.data, item);
        let changed = result.is_ok() && target(item).is_err();
        let _guard = self.writer.lock().map_err(|_| "订阅写入不可用")?;
        let latest = self.revision();
        let q = &latest.data["_quality"];
        if self.stopping()
            || !scheduled(&latest.data, k)
            || before.data["_quality"]["month"] != q["month"]
            || ["switch", "rejected", "manual", "retry", "later"]
                .iter()
                .any(|field| before.data["_quality"][*field][k] != q[*field][k])
            || before.data["_revisions"][k] != latest.data["_revisions"][k]
        {
            return Ok(());
        }
        let mut st = latest.data.clone();
        remove(&mut st["_quality"]["bindRetries"], k);
        st["_quality"]["titles"][k] = json!(label(item));
        // A rename or replacement during the lookup invalidates this result.
        if changed {
            st["_quality"]["retry"][k] = json!(now() + 60);
        } else {
            match result {
                Ok(Check::Cooling(until)) => {
                    self.quality_ready.lock().unwrap().remove(k);
                    cool(&mut st, k, until);
                }
                Ok(Check::Ready(choices)) => {
                    remove(&mut st["_quality"]["explanation"], k);
                    st["_quality"]["later"][k] = json!(true);
                    let mut offers = self.quality_ready.lock().unwrap();
                    offers.retain(|id, v| fresh(v) && st["_quality"]["later"][id] == true);
                    if offers.len() < 256 {
                        offers.insert(k.to_owned(), choices);
                    }
                }
                Ok(Check::Unmatched(errors, detail)) => {
                    unmatched(&mut st, k, errors, detail);
                }
                Ok(Check::Replaced) => {
                    finish(&mut st, k, "原文件已变动，停止换源", false);
                }
                Err(reason) => {
                    unmatched(&mut st, k, vec![reason.to_owned()], String::new());
                }
            }
        }
        self.commit(&st)?;
        Ok(())
    }
}

// Submission is serialized. Rebind to the catalogue and recheck the file,
// slot, and release identity before consuming a short-lived offer.
fn transfer(work: &mut Work<'_>, st: &mut Value, item: &Value) -> Result<Value> {
    let service = work.owner;
    let k = s(&item["itemId"]);
    if open_slots(st) == 0 || !scheduled(st, k) || st["_quality"]["later"][k] != true {
        return Ok(json!({}));
    }
    let Some(mut choices) = service.quality_ready.lock().unwrap().remove(k) else {
        return Ok(json!({}));
    };
    if !fresh(&choices) || choices[0]["movie"] != *item {
        return Ok(json!({}));
    }
    let (path, _, _) = target(item)?;
    // Re-rank cached offers using activity received since the review.
    let availability = failover::Availability::for_work(st, k, now(), &item["ref"]);
    choices.sort_by_key(|v| {
        let hash = failover::Availability::digest(v).unwrap_or_default();
        let rank = availability.rank(&st["_quality"]["rejected"][k], &v["version"], &hash);
        Reverse(priority(&v["version"], rank))
    });
    let mut occupied = false;
    let mut cooling = false;
    for choice in choices {
        reserve_space(
            path.parent().unwrap(),
            &st["_upgrades"],
            choice["version"]["size"].as_u64().unwrap_or(0),
        )?;
        let key = id();
        cache_choices(service, vec![(key.clone(), choice)]);
        match operate(
            work,
            st,
            &json!({"op":"download","choice":key,"_movie":item}),
        ) {
            Err(failover::COOLING) => cooling = true,
            Err(downloads::IN_FLIGHT) => occupied = true,
            Err(downloads::DUPLICATE) => continue,
            Err("下载器拒绝任务") => {
                work.seal(st)?;
                return Ok(failover::reject(st, k, "下载失败，qBittorrent 拒绝任务"));
            }
            Err(e) => return Err(e),
            Ok(_) => return Ok(json!({"waiting":true})),
        }
    }
    if cooling {
        return Err(failover::COOLING);
    }
    if occupied {
        return Err(downloads::IN_FLIGHT);
    }
    work.seal(st)?;
    Ok(unmatched(
        st,
        k,
        vec![],
        "下载器已有相同版本或清单已失效".to_owned(),
    ))
}

fn cancel(st: &mut Value, k: &str, cleanup_required: bool) {
    failover::discard_standby(st, k);
    if st["_quality"]["rejected"][k].is_object() {
        remove(&mut st["_quality"]["rejected"][k], "retrySince");
    }
    if cleanup_required {
        cleanup::abandon(st, k);
    }
    remove(&mut st["_upgrades"], k);
    if let Some(ids) = st["_quality"]["recheck"].as_array_mut() {
        ids.retain(|id| id != k);
    }
    for field in [
        "manual",
        "retry",
        "later",
        "switch",
        "bindRetries",
        "titles",
        "errors",
    ] {
        remove(&mut st["_quality"][field], k);
    }
}

fn operate(work: &mut Work<'_>, st: &mut Value, b: &Value) -> Result<Value> {
    let service = work.owner;
    let item = &b["_movie"];
    let k = s(&item["itemId"]);
    let op = s(&b["op"]);
    let (path, prior, mut show) = target(item)?;
    // A receipt poll only needs the catalogue binding and file identity.
    // Probe at review, on a possible size regression, and before verification.
    let polling = op == "advance" && st["_upgrades"][k].is_object();
    let current = if polling { Value::Null } else { probe(&path)? };
    let n = s(&item["episode"]).parse::<i64>().unwrap_or(1);
    let revision = rows(&st["_revisions"][k])
        .last()
        .filter(|x| x["current"] == prior)
        .map(|x| x["tag"].clone())
        .unwrap_or_default();
    let mut j = st["_upgrades"][k].clone();
    if op == "status" && j["_parkedUntil"].is_number() {
        return Ok(json!({"current":current,"job":public(&j)}));
    }
    if op == "status" && j.is_null() {
        let result = rows(&st["_quality"]["recent"])
            .iter()
            .find(|r| r["movieId"] == k);
        let mapped = rows(&st["_revisions"][k])
            .last()
            .is_some_and(|r| r["mapped"] == true);
        return Ok(
            json!({"current":current,"restore":revision,"mapped":mapped,"reason":result.map(|r|s(&r["state"]))}),
        );
    }
    let library_kind = library_kind(item);
    delivery::guard(library_kind)?;
    let automatic = op == "advance";
    if op == "search" || automatic && j.is_null() {
        let history = &st["_quality"]["rejected"][k];
        let switching = &st["_quality"]["switch"][k];
        if automatic
            && switching.is_object()
            && (history["original"] != prior || history["ref"] != item["ref"])
        {
            work.seal(st)?;
            return Ok(finish(st, k, "原文件已变动，停止换源", false));
        }
        let Versions {
            mut options,
            records,
            errors,
            found,
            excluded,
            unresolved,
        } = versions(service, st, item, show, &current, &prior, automatic);
        cache_choices(service, records);
        if !automatic {
            return Ok(json!({"current":current,"versions":options,"errors":errors}));
        }

        let mut duplicate = false;
        let mut cooling = false;
        while let Some(best) = best_version(&options, &current) {
            if open_slots(st) == 0 {
                st["_quality"]["later"][k] = json!(true);
                return Ok(json!({}));
            }
            reserve_space(
                path.parent().unwrap(),
                &st["_upgrades"],
                best["size"].as_u64().unwrap_or(0),
            )?;
            let choice = best["choice"].clone();
            match operate(
                work,
                st,
                &json!({"op":"download","choice":choice,"_movie":item}),
            ) {
                Err("下载器拒绝任务") => {
                    work.seal(st)?;
                    return Ok(failover::reject(st, k, "下载失败，qBittorrent 拒绝任务"));
                }
                Err(e @ (downloads::DUPLICATE | failover::COOLING)) => {
                    cooling |= e == failover::COOLING;
                    duplicate = true;
                    options.retain(|v| v["choice"] != choice)
                }
                Err(e) => return Err(e),
                Ok(_) => return Ok(json!({"waiting":true})),
            }
        }
        if cooling {
            return Err(failover::COOLING);
        }
        let explanation = if duplicate {
            "下载器已有相同版本或清单已失效".to_owned()
        } else {
            explain(&options, &current, found, excluded, unresolved)
        };
        work.seal(st)?;
        let (errors, explanation) = checked_sources(&options, errors, explanation);
        return Ok(unmatched(st, k, errors, explanation));
    }
    if op == "restore" && j.is_null() && !revision.is_null() && revision == b["tag"] {
        let tag = s(&revision);
        if !model::matches("^[a-zA-Z0-9_-]+$", tag) {
            return Err("无效备份");
        }
        let src = path.with_file_name(format!(".quality-{tag}.bak"));
        let expected = rows(&st["_revisions"][k]).last().unwrap()["original"].clone();
        let verify_backup = || {
            if identity(&src)? != expected {
                return Err("备份已变动，无法恢复");
            }
            Ok(())
        };
        verify_backup()?;
        let edit = if rows(&st["_revisions"][k])
            .last()
            .is_some_and(|r| r["mapped"] == true)
        {
            Some(timeline::compare(
                &path,
                &src,
                &current,
                &probe(&src)?,
                item,
            )?)
        } else {
            None
        };
        let staged = disk::stage(&src, &path)?;
        let rollback = disk::UpgradeBackup::prepare(&path, &prior)?;
        work.install(st, verify_backup)?;
        if let Some(edit) = &edit {
            work.begin_switch(
                st,
                timeline::intent(item, &path, tag, &prior, &staged, edit, true)?,
            )?;
        }
        let (new, _) = rollback.install(
            staged,
            &path,
            &path.with_file_name(format!(".quality-{tag}.replaced")),
        )?;
        remove(st, "_switching");
        record(st, k, &prior, new, tag, None);
        return Ok(json!({"changed":true}));
    }
    if op == "download" && j.is_null() && st["live"] == true {
        if open_slots(st) == 0 {
            return Err("画质下载位已满，请稍后重试");
        }
        let choice = service.choices.lock().unwrap()[s(&b["choice"])].clone();
        if choice["movie"] != *item || num(&choice["until"]) <= now() {
            return Err("版本选择已失效，请重新搜索");
        }
        let standby = &st["_quality"]["standby"][k];
        if standby.is_object() && (standby["original"] != prior || standby["ref"] != item["ref"]) {
            return Err("原电影已改变，请取消本次升级");
        }
        let (qb, tasks) = Qb::poll();
        if !recovery::quality_slot(st, &tasks) {
            return Err(RESERVED);
        }
        let mut job = json!({"movieId":k,"kind":show["kind"],"title":label(item),"n":n,"number":n,"version":choice["version"],"original":prior,"ref":item["ref"],"url":choice["url"],"english":choice["english"]});
        if standby.is_object() {
            job["previousTransfer"] = standby["transferDetail"].clone();
        }
        if choice["linked"] == true {
            show = linked_anime(item).ok_or("番剧分集映射已变更")?;
            job["kind"] = json!("anime");
            job["n"] = choice["episode"].clone();
            show["season"] = choice["season"].clone();
            job["_linkedTarget"] = json!([
                item["qualityNumber"],
                item["qualitySeason"],
                item["season"],
                item["qualityLocal"],
                choice["season"]
            ]);
            job["_linkedBgm"] = item["qualityBgm"].clone();
        }
        show["_english"] = choice["english"].clone();
        downloads::selection::bind(&mut job, &show);
        if choice["episodeFile"].is_object() {
            job["_selectFeature"]["episodeFile"] = choice["episodeFile"].clone();
        }
        qb.submit_with(&mut |state| work.checkpoint(state), st, k, job, &tasks)?;
        merge(
            &mut st["_quality"],
            json!({"active":label(item),"owner":k,"release":choice["version"]["title"]}),
        );
        return Ok(json!({"current":current,"job":public(&st["_upgrades"][k])}));
    }
    if !j.is_object() || !automatic && op != "status" && b["tag"] != j["tag"] {
        return Err("任务已变化或调度已暂停，请刷新后重试");
    }
    let (qb, tasks) = if j["_xl"].is_object() {
        (Qb::disconnected(), vec![])
    } else {
        let qb = Qb::connect(15)?;
        let tasks = qb.tasks()?;
        (qb, tasks)
    };
    let t = match update(&mut j, &tasks) {
        Err(xunlei::FAILED) if automatic && j["original"] == prior && j["ref"] == item["ref"] => {
            st["_upgrades"][k]["transferDetail"] = json!(xunlei::FAILED);
            return failover::download_failed(work, st, k, "下载失败，迅雷拒绝任务");
        }
        result => result?,
    };
    st["_upgrades"][k] = j.clone();
    if op == "cancel" {
        work.seal(st)?;
        cancel(st, k, t.is_some());
        return Ok(json!({"current":current,"restore":revision}));
    }
    if op == "status" {
        return Ok(json!({"current":current,"job":public(&j)}));
    }
    if j["original"] != prior || j["ref"] != item["ref"] {
        return Err("原电影已改变，请取消本次升级");
    }
    // A suspended qB transfer stays bound to the same tag, hash, path and
    // original. Reserve the slot durably before asking qB to resume.
    if automatic && (j["_parkedUntil"].is_number() || j["_resuming"] == true) {
        if j["_parkedUntil"].is_number() && (num(&j["_parkedUntil"]) > now() || open_slots(st) == 0)
        {
            st["_upgrades"][k]["state"] = json!("已暂停，保留进度");
            return Ok(json!({"waiting":true}));
        }
        if let Some(task) = t.as_ref() {
            // A stop acknowledgement can arrive after the first poll.
            // Recount external downloads as well as our reserved jobs.
            if j["_xl"].is_null() && recovery::stopped(task) && !recovery::quality_slot(st, &tasks)
            {
                let saved = &mut st["_upgrades"][k];
                saved["_parkedUntil"] = json!(now());
                saved["state"] = json!("已暂停，保留进度");
                st["_quality"]["retry"][k] = json!(now() + 30);
                return Ok(json!({"waiting":true}));
            }
            if j["_xl"].is_object()
                && recovery::stopped(task)
                && downloads::xunlei_load(st) >= downloads::XUNLEI_SLOTS
            {
                st["_quality"]["retry"][k] = json!(now() + 60);
                return Ok(json!({"waiting":true}));
            }
            remove(&mut j, "_parkedUntil");
            if recovery::stopped(task) {
                j["_resuming"] = json!(true);
                j["state"] = json!("等待下载器确认");
                st["_upgrades"][k] = j;
                st["_quality"]["retry"][k] = json!(now() + 30);
                work.checkpoint(st)?;
                let start = if st["_upgrades"][k]["_xl"].is_object() {
                    xunlei::control(&mut st["_upgrades"][k], "startTask")
                } else {
                    qb.action("start", task)
                };
                if start.is_err() {
                    // A lost response is ambiguous. Poll the same receipt again.
                    st["_quality"]["retry"][k] = json!(now() + 60);
                }
                return Ok(json!({"waiting":true}));
            }
            remove(&mut j, "_resuming");
            remove(&mut j, "transferDetail");
            st["_upgrades"][k] = j.clone();
        } else {
            work.seal(st)?;
            return Ok(failover::reject(st, k, "下载失败，暂停任务已不在下载器"));
        }
    }
    // A long-running, paused or queued torrent is not a missing submission.
    if automatic && t.is_none() && now() - num(&j["at"]) > 48 * 3600 {
        work.seal(st)?;
        return Ok(finish(st, k, "下载超时，保留原版", false));
    }
    if automatic && t.is_none() {
        remove(&mut st["_upgrades"][k], "_watch");
    }
    if automatic && let Some(task) = t.as_ref() {
        if matches!(s(&task["state"]), "downloading" | "forcedDL" | "stalledDL")
            && num(&j["version"]["size"]) > 0
            && num(&j["version"]["size"]) < num(&prior[2])
            && num(&j["version"]["height"]) > num(&probe(&path)?["height"])
        {
            work.seal(st)?;
            return Ok(failover::reject(st, k, "核验未通过，预估总码率低于原版"));
        }
        if matches!(s(&task["state"]), "error" | "missingFiles") {
            return failover::download_failed(work, st, k, "下载失败，保留原版");
        }
        if matches!(
            s(&task["state"]),
            "downloading" | "forcedDL" | "metaDL" | "forcedMetaDL" | "stalledDL"
        ) && j["_expected"].is_string()
            && num(&j["at"]) > 0
            && now() - num(&j["at"]) >= 86400
            && (j["_parks"].is_null() || task["progress"].as_f64() == Some(0.))
            && task["progress"].as_f64().is_some_and(|p| p < 0.95)
        {
            if j["_xl"].is_object() {
                st["_upgrades"][k]["_stopping"] = json!(true);
                work.checkpoint(st)?;
                xunlei::control(&mut j, "stop")?;
                if !recovery::stopped(&xunlei::receipt(&mut j)?) {
                    st["_quality"]["retry"][k] = json!(now() + 30);
                    return Ok(json!({"waiting":true}));
                }
            }
            return failover::download_failed(work, st, k, "下载超时，24 小时进度不足 95%");
        }
    }
    if automatic
        && let Some(task) = t.as_ref()
        && failover::rebalance(work, st, k, task)?
    {
        st["_quality"]["retry"][k] = json!(now() + 5);
        return Ok(json!({"waiting":true}));
    }
    if automatic
        && let Some(task) = t.as_ref()
        && failover::stalled(work, st, &qb, k, task)?
    {
        if !j["_xl"].is_object() && task["progress"].as_f64().is_some_and(|p| p > 0.) {
            work.seal(st)?;
            let switch =
                st["_upgrades"][k]["_slowStop"] == true || num(&st["_upgrades"][k]["_parks"]) > 0;
            failover::park(st, k);
            if switch {
                failover::seek_alternate(st, k);
            }
            return Ok(json!({"waiting":true}));
        }
        return failover::download_failed(work, st, k, "下载停滞，已暂停该版本");
    }
    if automatic && st["_upgrades"][k]["_parkedUntil"].is_number() {
        return Ok(json!({"waiting":true}));
    }
    if automatic
        && let Some(t) = t.as_ref()
        && downloads::selection::ready(&j, t)
    {
        match downloads::selection::prepare(&qb, &mut j) {
            Ok(true) => {
                st["_upgrades"][k] = j.clone();
                work.checkpoint(st)?;
                qb.action("start", t)?;
                // Sample the newly started receipt before yielding to more
                // admissions. A delayed qB acknowledgement gets a fast poll.
                let job = &mut st["_upgrades"][k];
                if let Ok(tasks) = qb.tasks()
                    && let Ok(Some(started)) = downloads::task(&tasks, job)
                    && recovery::stalled(started)
                    && qb.online()
                {
                    let window = failover::window_for(
                        started,
                        recovery::seconds("QB_STALL_SECONDS"),
                        failover::waiting(st, now()),
                    );
                    let job = &mut st["_upgrades"][k];
                    recovery::observe(job, started, window, now());
                    if job["_watch"].is_object() {
                        job["_watch"]["window"] = json!(window);
                    }
                }
                st["_quality"]["retry"][k] = json!(now() + 3);
                return Ok(json!({"waiting":true}));
            }
            Err(downloads::selection::INVALID) => {
                cleanup::enqueue(st, k, true);
                let message = format!("核验未通过，保留原版（{}）", downloads::selection::INVALID);
                work.seal(st)?;
                return Ok(failover::reject(st, k, &message));
            }
            Err(error) => return Err(error),
            Ok(false) => {}
        }
    }
    if j["state"] != "待核验" {
        if automatic {
            st["_quality"]["retry"][k] = json!(failover::next_poll(&st["_upgrades"][k], now()));
            // An asynchronous pause acknowledgement is due before ordinary polls.
            let waiting = plan(st, &json!({}))?["itemId"].is_null();
            return Ok(json!({"waiting":waiting}));
        }
        return Err("下载尚未完成");
    }
    let current = if polling { probe(&path)? } else { current };
    if j["_linkedBgm"].is_number() {
        let link = &j["_linkedTarget"];
        let changed = if link.is_null() {
            j["n"] != item["qualityNumber"]
        } else {
            let season = if j["n"] == item["qualityNumber"] && num(&item["qualitySeason"]) > 0 {
                num(&item["qualitySeason"])
            } else {
                num(&show["season"])
            };
            *link
                != json!([
                    item["qualityNumber"],
                    item["qualitySeason"],
                    item["season"],
                    item["qualityLocal"],
                    season
                ])
                || (j["n"] != item["qualityNumber"]
                    && !(item["qualityLocal"] == true && j["n"] == n))
        };
        if j["_linkedBgm"] != item["qualityBgm"] || changed || j["number"] != n {
            work.seal(st)?;
            return Ok(rejected_video(st, k, "番剧分集映射已变更"));
        }
        show = linked_anime(item).ok_or("番剧分集映射已变更")?;
        if !link.is_null() {
            show["season"] = link[4].clone();
        }
    } else {
        j["n"] = json!(n);
    }
    show["_english"] = j["english"].clone();
    let verify = || {
        let (src, _) = delivery::candidate(&show, &j)?;
        let checked = identity(&src)?;
        let mut actual = probe(&src)?;
        if automatic {
            subtitles::recover_language(&path, &src, &current, &mut actual);
            subtitles::verify_extension(&path, &src, &current, &mut actual);
        }
        let duration = current["duration"].as_f64().unwrap_or_default();
        let updated = actual["duration"].as_f64().unwrap_or_default();
        let edit = if automatic
            && item.get("resumeCount").is_some()
            && subtitles::needs_mapping(
                &path,
                &src,
                duration,
                updated,
                item["resumePosition"].as_f64(),
            ) {
            let edit = timeline::compare(&path, &src, &current, &actual, item)?;
            actual["_verifiedEdit"] = json!(true);
            Some(edit)
        } else {
            None
        };
        // Check the downloaded file before adding any previous tracks or fonts.
        safe(&current, &actual, &j, automatic)?;
        Ok((src, checked, actual, edit))
    };
    let (src, checked, actual, edit) = match verify() {
        Err(e) if automatic && !temporary(e) && identity(&path)? == prior => {
            work.seal(st)?;
            return Ok(rejected_video(st, k, e));
        }
        result => result?,
    };
    if op == "inspect" {
        st["_upgrades"][k]["checked"] = checked;
        return Ok(json!({"current":current,"job":public(&j),"actual":actual}));
    }
    verify_replacement(op, &j, &src, &checked)?;
    let tag = s(&j["tag"]);
    let backup = path.with_file_name(format!(".quality-{tag}.bak"));
    let stage = if let Some(edit) = &edit {
        edit.stage(&path, &src, &current, &actual, &j)
    } else {
        subtitles::stage(&path, &src, &current, &actual, &j, automatic)
    };
    let tmp = match stage {
        Err(e) if automatic && !temporary(e) && identity(&path)? == prior => {
            work.seal(st)?;
            return Ok(rejected_video(st, k, e));
        }
        result => result?,
    };
    delivery::mark_movie(&show, tmp.as_file());
    let rollback = disk::UpgradeBackup::prepare(&path, &prior)?;
    work.install(st, || verify_replacement(op, &j, &src, &checked))?;
    if let Some(edit) = &edit {
        work.begin_switch(
            st,
            timeline::intent(item, &path, tag, &prior, &tmp, edit, false)?,
        )?;
    }
    let (new, saved) = rollback.install(tmp, &path, &backup)?;
    remove(st, "_switching");
    cleanup::published(st, &j, library_kind, json!([&src, checked, &path, new]));
    let outcome = if automatic {
        finish(st, k, "已升级", true)
    } else {
        json!({"changed":true})
    };
    record(st, k, &prior, new, tag, Some(&saved));
    if edit.is_some() {
        timeline::mark(st, k);
    }
    Ok(outcome)
}
fn temporary(reason: &str) -> bool {
    matches!(
        reason,
        "下载目录尚未同步"
            | "媒体暂时无法读写"
            | "磁盘空间不足"
            | "下载目录映射错误"
            | "文件已变动或路径无效"
            | "拒绝符号链接"
    )
}

fn failure(reason: &str) -> String {
    let detail = reason
        .trim_end_matches("，保留原版")
        .trim_end_matches("，已保留原版");
    format!("核验未通过，保留原版（{detail}）")
}

fn rejected_video(st: &mut Value, k: &str, reason: &str) -> Value {
    cleanup::enqueue(st, k, false);
    failover::reject(st, k, &failure(reason))
}

fn label(item: &Value) -> String {
    if item["kind"] == "av" {
        "私密视频".into()
    } else if !s(&item["episode"]).is_empty() {
        format!(
            "{} · S{} E{}",
            s(&item["title"]),
            s(&item["season"]),
            s(&item["episode"])
        )
    } else {
        s(&item["title"]).to_owned()
    }
}
fn transfer_plan(service: &Acquisition, st: &Value, plan: Value) -> Value {
    let job = &st["_upgrades"][s(&plan["itemId"])];
    if plan["due"] != true
        && job["_stopping"] != true
        && job["_resuming"] != true
        && !deadline_due(job, now())
        && !selection_due(job, &st["_quality"]["retry"][s(&plan["itemId"])])
        && job["_parkedUntil"].is_null()
        && st["live"] == true
        && open_slots(st) > 0
        && let Some(k) = service.ready_transfer(st)
    {
        return json!({"itemId":k});
    }
    plan
}

pub(crate) fn execute(service: &Acquisition, b: &Value) -> Result<Value> {
    // An ordinary scheduler tick is advisory. Read the published revision
    // without waiting behind unrelated writes. Advance revalidates the job.
    if b["op"] == "plan" && b["transfers"] == true {
        let revision = service.revision();
        let st = &revision.data;
        if st["live"] != true {
            return Ok(json!({}));
        }
        let q = &st["_quality"];
        if (s(&b["month"]).is_empty() || b["month"] == q["month"])
            && (!q["month"].is_string() || !q["failures"].is_null())
        {
            let jobs = &st["_upgrades"];
            let plan = due_job(jobs, q, open_slots(st), now())
                .map_or_else(|| json!({}), |k| json!({"itemId":k}));
            return Ok(transfer_plan(service, st, plan));
        }
    }
    transaction::execute(service, b)
}

#[cfg(test)]
pub fn command(service: &Acquisition, st: &mut Value, b: &Value) -> Result<Value> {
    dispatch(&mut Work::fixture(service), st, b)
}

fn dispatch(work: &mut Work<'_>, st: &mut Value, b: &Value) -> Result<Value> {
    let service = work.owner;
    let op = s(&b["op"]);
    if op == "plan" {
        let plan = plan(st, b)?;
        return Ok(if b["transfers"] == true {
            transfer_plan(service, st, plan)
        } else {
            plan
        });
    }
    if matches!(op, "advance" | "upgrade" | "defer") && st["live"] != true {
        return Err("调度已暂停");
    }
    let k = if op == "defer" {
        s(&b["itemId"])
    } else {
        s(&b["_movie"]["itemId"])
    };
    if k.is_empty() {
        return Err("缺少影片编号");
    }
    if op == "defer" && b["review"] == true && !scheduled(st, k) {
        return Ok(json!({}));
    }
    match op {
        "defer" if b["busy"] == true || b["unavailable"] == true => {
            st["_quality"]["retry"][k] = json!(now() + 600);
            Ok(json!({}))
        }
        "defer" => {
            // A scan can temporarily invalidate the catalogue binding. Keep
            // the downloader receipt and re-bind before touching either file.
            let retries = num(&st["_quality"]["bindRetries"][k]);
            if retries < 3 && b["reason"].is_string() {
                st["_quality"]["bindRetries"][k] = json!(retries + 1);
                st["_quality"]["retry"][k] = json!(now() + 300);
                return Ok(json!({"waiting":true}));
            }
            cleanup::abandon(st, k);
            let reason = b["reason"].as_str().unwrap_or("文件不可用");
            Ok(finish(st, k, reason, false))
        }
        "upgrade" => {
            // Explicitly rechecking an already parked receipt should not wait
            // through the entire exponential backoff or lose its partial.
            if st["_upgrades"][k]["_parkedUntil"].is_number() && !failover::seek_alternate(st, k) {
                st["_upgrades"][k]["_parkedUntil"] = json!(now());
                st["_quality"]["retry"][k] = json!(now());
            }
            if st["_upgrades"][k].is_null() {
                let q = &mut st["_quality"];
                if rows(&q["failures"])
                    .iter()
                    .any(|r| r["movieId"] == k && failover::retryable(s(&r["state"])))
                {
                    // Give previously failed releases one more chance, only on
                    // explicit request. Never reuse a filtered, cached offer.
                    if q["rejected"][k].is_object() {
                        q["rejected"][k]["retrySince"] = json!(now());
                    }
                    for key in ["retry", "later", "switch", "bindRetries"] {
                        remove(&mut q[key], k);
                    }
                    service.quality_ready.lock().unwrap().remove(k);
                }
                q["manual"][k] = json!(label(&b["_movie"]))
            }
            Ok(json!({"queued":true}))
        }
        "advance" => {
            remove(&mut st["_quality"]["bindRetries"], k);
            if st["_upgrades"][k].is_null()
                && st["_quality"]["manual"][k].is_null()
                && !rows(&st["_quality"]["recheck"]).contains(&json!(k))
                && !rows(&st["_quality"]["remaining"]).contains(&json!(k))
            {
                return Ok(json!({}));
            }
            st["_quality"]["titles"][k] = json!(label(&b["_movie"]));
            let outcome = if b["transfers"] == true && st["_upgrades"][k].is_null() {
                transfer(work, st, &b["_movie"])
            } else {
                operate(work, st, b)
            };
            if outcome == Err(transaction::STALE) || st["_switching"].is_object() {
                return outcome;
            }
            let original = if outcome.is_err() && st["_upgrades"][k].is_object() {
                let job = &st["_upgrades"][k];
                target(&b["_movie"]).is_ok_and(|(_, fp, _)| {
                    fp == job["original"] && b["_movie"]["ref"] == job["ref"]
                })
            } else {
                false
            };
            if outcome.is_err() {
                work.seal(st)?;
            }
            Ok(outcome.unwrap_or_else(|reason| advance_error(st, k, reason, original)))
        }
        _ => operate(work, st, b),
    }
}

fn advance_error(st: &mut Value, k: &str, reason: &str, original: bool) -> Value {
    match reason {
        failover::COOLING if st["_upgrades"][k].is_null() => {
            cool(st, k, now() + 300);
            json!({"waiting":true})
        }
        RESERVED | downloads::IN_FLIGHT if st["_upgrades"][k].is_null() => {
            st["_quality"]["later"][k] = json!(true);
            st["_quality"]["retry"][k] = json!(now() + 300);
            json!({"waiting":true})
        }
        reason if st["_upgrades"][k].is_object() => {
            let job = &mut st["_upgrades"][k];
            if job["_xl"].is_object() && job["_xl"]["id"].is_null() && reason == xunlei::ERROR {
                // An accepted request may still be in flight. Retain the idempotency key.
                job["state"] = json!("等待迅雷确认");
                st["_quality"]["retry"][k] = json!(now() + 300);
                return json!({});
            }
            let retries = num(&job["verificationRetries"]);
            if retries < 3 && (job["state"] != "待核验" || temporary(reason)) {
                job["verificationRetries"] = json!(retries + 1);
                st["_quality"]["retry"][k] = json!(now() + 300);
                return json!({"waiting":true});
            }
            if original {
                if job["state"] == "待核验" {
                    cleanup::enqueue(st, k, false);
                } else if job["state"] == "下载中" || job["_xl"]["id"].is_string() {
                    cleanup::abandon(st, k);
                }
            }
            finish(st, k, &failure(reason), false)
        }
        reason => {
            st["_quality"]["errors"][k] = json!(reason);
            finish(st, k, "资源检查失败", false)
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/quality/tests.rs"]
mod tests;
