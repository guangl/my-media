//! Catalogue-bound quality checks and recoverable replacements.
use crate::discovery::quality_episode;
use crate::{
    Acquisition, Result,
    delivery::{self, identity, probe},
    downloads::{self, Qb},
    entries, feeds, id, merge, model, now, num, project, recovery, releases, remove, rows, s,
    xunlei,
};
use media_organizer_core::disk::delivery as disk;
use regex::Regex;
#[cfg(not(test))]
use rustix::fs::statvfs;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
};
#[cfg(test)]
use tests::statvfs;

pub(crate) mod cleanup;
pub(crate) mod failover;
mod subtitles;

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
    if job["phase"].is_string() {
        v["state"] = job["phase"].clone()
    }
    v
}
fn engine(job: &Value) -> &'static str {
    if job["_xl"].is_object() {
        "迅雷"
    } else {
        "qBittorrent"
    }
}

pub fn snapshot(st: &Value, out: &mut Value) {
    let jobs = &st["_upgrades"];
    let queue = &st["_quality"];
    let mut upgrades: Vec<_> = entries(jobs).map(|(_, j)| public(j)).collect();
    for (k, title) in entries(&queue["manual"]).filter(|(k, _)| jobs[*k].is_null()) {
        let state = if queue["later"][k] == true {
            "等待下载位"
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
            upgrades.push(json!({"movieId":k,"title":queue["titles"][k],"at":0,"tag":format!("queued-{k}"),"state":"等待下载位","progress":0,"speed":0,"version":{"title":""}}));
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
// A long transfer can keep its progress without holding the only download slot.
fn capacity(jobs: &Value) -> bool {
    let mut active = entries(jobs);
    let Some((_, job)) = active.next() else {
        return true;
    };
    active.next().is_none() && num(&job["at"]) > 0 && now() - num(&job["at"]) >= 3600
}

fn plan(st: &mut Value, b: &Value) -> Result<Value> {
    if st["live"] != true {
        return Ok(json!({}));
    }
    let jobs = st["_upgrades"].clone();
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
    if let Some((k, _)) = entries(&jobs)
        .filter(|(k, _)| num(&q["retry"][*k]) <= time)
        .min_by_key(|(k, _)| num(&q["retry"][*k]))
    {
        return Ok(json!({"itemId":k}));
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
            && (capacity(&jobs) || q["later"][k].is_null())
            && num(&q["retry"][k]) <= now()
        {
            return Ok(json!({"itemId":k}));
        }
    }
    Ok(json!({}))
}
fn finish(st: &mut Value, k: &str, reason: &str, changed: bool) -> Value {
    let job = st["_upgrades"][k].clone();
    remove(&mut st["_upgrades"], k);
    let q = &mut st["_quality"];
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
    json!({"title":title,"source":source,"size":size,"seeders":r["seeders"],"height":releases::height(title),"bitrate":(size as f64*8./current["duration"].as_f64().unwrap_or(1.)).round()as i64,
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
fn record(st: &mut Value, k: &str, prior: &Value, new: Value, tag: &str, restore: bool) {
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
    let mut revisions = rows(&st["_revisions"][k]).to_vec();
    if restore {
        revisions.pop();
    } else {
        revisions.push(json!({"original":prior,"current":new,"tag":tag}));
        remove(&mut st["_upgrades"], k)
    }
    st["_revisions"][k] = json!(revisions)
}
fn lossless(v: &Value) -> bool {
    s(&v["audio"])
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| matches!(word, "FLAC" | "TRUEHD" | "ALAC"))
}

fn best_version<'a>(options: &'a [Value], current: &Value) -> Option<&'a Value> {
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
                num(&v["height"]),
                v["medium"] == "BDRemux",
                v["medium"] == "蓝光",
                !s(&v["subtitles"]).is_empty(),
                num(&v["bitrate"]),
                num(&v["seeders"]),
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
    Some(show)
}

// Adjacent episodes share a public feed. Never reuse personal, failed or
// incomplete lookups. The selected episode and its file are resolved afresh.
fn public_feed(service: &Acquisition, show: &Value) -> (Vec<Value>, Vec<String>) {
    let id = num(&show["bgm"]);
    if let Some((subject, until, list)) = &*service.quality_feed.lock().unwrap()
        && *subject == id
        && *until > now()
    {
        return (list.clone(), vec![]);
    }
    let result = feeds::releases(service, show);
    if id > 0 && result.1.is_empty() && !result.0.is_empty() && result.0.len() <= 1500 {
        *service.quality_feed.lock().unwrap() = Some((id, now() + 900, result.0.clone()));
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
        errors.extend(issues);
        show["_qualityBgm"] = item["qualityBgm"].clone();
        show["qualityTitle"] = anime["title"].clone();
        show["qualityOriginal"] = anime["originalTitle"].clone();
    }
    if show["kind"] == "series" {
        show["_qualityEpisode"] = json!(n);
    }
    match crate::search(st, show) {
        Ok(items) => list.extend(items),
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

fn operate(service: &Acquisition, st: &mut Value, b: &Value) -> Result<Value> {
    let item = &b["_movie"];
    let k = s(&item["itemId"]);
    let op = s(&b["op"]);
    let (path, prior, mut show) = target(item)?;
    let current = probe(&path)?;
    let n = s(&item["episode"]).parse::<i64>().unwrap_or(1);
    let revision = rows(&st["_revisions"][k])
        .last()
        .filter(|x| x["current"] == prior)
        .map(|x| x["tag"].clone())
        .unwrap_or_default();
    let mut j = st["_upgrades"][k].clone();
    if op == "status" && j.is_null() {
        return Ok(json!({"current":current,"restore":revision}));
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
            return Ok(finish(st, k, "原文件已变动，停止换源", false));
        }
        let (list, mut errors) = candidates(service, st, item, &mut show, n);
        let mut urls = HashSet::new();
        let found = list.len();
        let (mut excluded, mut unresolved) = (0, 0);
        let mut options = vec![];
        let mut records = vec![];
        let until = now() + 900;
        for r in list {
            let linked = r["_linked"] == true;
            let anime = linked || show["kind"] == "anime";
            let episode = if linked {
                num(&item["qualityNumber"])
            } else {
                n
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
                    || releases::episode(s(&r["title"]))
                        .is_some_and(|(season, _)| season != num(&show["season"]))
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
            let r = if anime {
                match quality_episode(r, num(&show["season"]), episode) {
                    Ok(Some(release)) => release,
                    Ok(None) => {
                        unresolved += 1;
                        continue;
                    }
                    Err(error) => {
                        errors.push(error.into());
                        continue;
                    }
                }
            } else {
                r
            };
            if !s(&r["url"]).is_empty() && !urls.insert(s(&r["url"]).to_owned()) {
                continue;
            }
            let mut version = describe(
                &r,
                &current,
                if s(&r["url"]).starts_with("https://mikanani.me/") {
                    "蜜柑"
                } else if anime {
                    "AniBT"
                } else {
                    releases::INDEX
                },
            );
            if show["kind"] == "av" {
                version["title"] = json!(format!("私密视频 {}p", version["height"]));
            }
            if failover::excluded(
                history,
                &prior,
                &item["ref"],
                s(&version["title"]),
                downloads::magnet(s(&r["url"])).as_deref().unwrap_or(""),
            ) {
                excluded += 1;
                continue;
            }
            let choice = id();
            records.push((choice.clone(),json!({"until":until,"movie":item,"url":r["url"],"version":version,"english":matcher["_english"],"linked":linked,"episodeFile":r["episodeFile"]})));
            version["choice"] = json!(choice);
            options.push(version);
            if !automatic && options.len() >= 150 {
                break;
            }
        }
        cache_choices(service, records);
        if !automatic {
            return Ok(json!({"current":current,"versions":options,"errors":errors}));
        }
        let previous = s(&switching["reason"]).to_owned();
        let mut duplicate = false;
        while let Some(best) = best_version(&options, &current) {
            if !capacity(&st["_upgrades"]) {
                st["_quality"]["later"][k] = json!(true);
                return Ok(json!({}));
            }
            check_space(path.parent().unwrap(), best["size"].as_u64().unwrap_or(0))?;
            let choice = best["choice"].clone();
            match operate(
                service,
                st,
                &json!({"op":"download","choice":choice,"_movie":item}),
            ) {
                Err("下载器拒绝任务") => {
                    return Ok(failover::reject(st, k, "下载失败，qBittorrent 拒绝任务"));
                }
                Err(downloads::DUPLICATE) => {
                    duplicate = true;
                    options.retain(|v| v["choice"] != choice)
                }
                Err(e) => return Err(e),
                Ok(_) => return Ok(json!({"waiting":true})),
            }
        }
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
            st["_quality"]["explanation"][k] = json!(if duplicate {
                "下载器已有相同版本或清单已失效".to_owned()
            } else {
                explain(&options, &current, found, excluded, unresolved)
            });
        }
        return Ok(finish(st, k, &reason, false));
    }
    if op == "restore" && j.is_null() && !revision.is_null() && revision == b["tag"] {
        let tag = s(&revision);
        if !model::matches("^[a-zA-Z0-9_-]+$", tag) {
            return Err("无效备份");
        }
        let src = path.with_file_name(format!(".quality-{tag}.bak"));
        if identity(&src)? != rows(&st["_revisions"][k]).last().unwrap()["original"] {
            return Err("备份已变动，无法恢复");
        }
        let new = disk::replace(
            &src,
            &path,
            &prior,
            &path.with_file_name(format!(".quality-{tag}.replaced")),
        )?;
        record(st, k, &prior, new, tag, true);
        return Ok(json!({"changed":true}));
    }
    if op == "download" && j.is_null() && st["live"] == true {
        let choice = service.choices.lock().unwrap()[s(&b["choice"])].clone();
        if choice["movie"] != *item || num(&choice["until"]) <= now() {
            return Err("版本选择已失效，请重新搜索");
        }
        let (qb, tasks) = Qb::poll();
        let mut job = json!({"movieId":k,"kind":show["kind"],"title":label(item),"n":n,"number":n,"version":choice["version"],"original":prior,"ref":item["ref"],"url":choice["url"],"english":choice["english"]});
        if choice["linked"] == true {
            show = linked_anime(item).ok_or("番剧分集映射已变更")?;
            job["kind"] = json!("anime");
            job["n"] = item["qualityNumber"].clone();
            job["_linkedBgm"] = item["qualityBgm"].clone();
        }
        show["_english"] = choice["english"].clone();
        downloads::selection::bind(&mut job, &show);
        if choice["episodeFile"].is_object() {
            job["_selectFeature"]["episodeFile"] = choice["episodeFile"].clone();
        }
        qb.submit(service, st, k, job, &tasks)?;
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
            return failover::download_failed(service, st, k, "下载失败，迅雷拒绝任务");
        }
        result => result?,
    };
    st["_upgrades"][k] = j.clone();
    if op == "cancel" {
        if t.is_some() {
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
        return Ok(json!({"current":current,"restore":revision}));
    }
    if op == "status" {
        return Ok(json!({"current":current,"job":public(&j)}));
    }
    if j["original"] != prior || j["ref"] != item["ref"] {
        return Err("原电影已改变，请取消本次升级");
    }
    // A long-running, paused or queued torrent is not a missing submission.
    if automatic && t.is_none() && now() - num(&j["at"]) > 48 * 3600 {
        return Ok(finish(st, k, "下载超时，保留原版", false));
    }
    if automatic && t.is_none() {
        remove(&mut st["_upgrades"][k], "_watch");
    }
    if automatic && let Some(task) = t.as_ref() {
        if matches!(s(&task["state"]), "downloading" | "forcedDL" | "stalledDL")
            && num(&j["version"]["height"]) > num(&current["height"])
            && num(&j["version"]["size"]) > 0
            && num(&j["version"]["size"]) < num(&current["size"])
        {
            return Ok(failover::reject(st, k, "核验未通过，预估总码率低于原版"));
        }
        if matches!(s(&task["state"]), "error" | "missingFiles") {
            return failover::download_failed(service, st, k, "下载失败，保留原版");
        }
        if matches!(
            s(&task["state"]),
            "downloading" | "forcedDL" | "metaDL" | "forcedMetaDL" | "stalledDL"
        ) && j["_expected"].is_string()
            && num(&j["at"]) > 0
            && now() - num(&j["at"]) >= 86400
            && task["progress"].as_f64().is_some_and(|p| p < 0.95)
        {
            if j["_xl"].is_object() {
                st["_upgrades"][k]["_stopping"] = json!(true);
                service.commit(st)?;
                xunlei::control(&mut j, "stop")?;
                if !recovery::stopped(&xunlei::receipt(&mut j)?) {
                    st["_quality"]["retry"][k] = json!(now() + 30);
                    return Ok(json!({"waiting":true}));
                }
            }
            return failover::download_failed(service, st, k, "下载超时，24 小时进度不足 95%");
        }
    }
    if automatic
        && let Some(task) = t.as_ref()
        && failover::stalled(service, st, &qb, k, task)?
    {
        return failover::download_failed(service, st, k, "下载停滞，已暂停该版本");
    }
    if automatic
        && let Some(t) = t.as_ref()
        && downloads::selection::ready(&j, t)
    {
        match downloads::selection::prepare(&qb, &mut j) {
            Ok(true) => {
                st["_upgrades"][k] = j.clone();
                service.commit(st)?;
                qb.action("start", t)?;
            }
            Err(downloads::selection::INVALID) => {
                cleanup::enqueue(st, k, true);
                let message = format!("核验未通过，保留原版（{}）", downloads::selection::INVALID);
                return Ok(failover::reject(st, k, &message));
            }
            Err(error) => return Err(error),
            Ok(false) => {}
        }
    }
    if j["state"] != "待核验" {
        if automatic {
            st["_quality"]["retry"][k] = json!(now() + 30);
            // Poll this job in 30 seconds, but keep checking other catalogue items.
            let waiting = plan(st, &json!({}))?["itemId"].is_null();
            return Ok(json!({"waiting":waiting}));
        }
        return Err("下载尚未完成");
    }
    if j["_linkedBgm"].is_number() {
        if j["_linkedBgm"] != item["qualityBgm"]
            || j["n"] != item["qualityNumber"]
            || j["number"] != n
        {
            return Ok(rejected_video(st, k, "番剧分集映射已变更"));
        }
        show = linked_anime(item).ok_or("番剧分集映射已变更")?;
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
        }
        // Check the downloaded file before adding any previous tracks or fonts.
        safe(&current, &actual, &j, automatic)?;
        Ok((src, checked, actual))
    };
    let (src, checked, actual) = match verify() {
        Err(e) if automatic && !temporary(e) && identity(&path)? == prior => {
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
    let tmp = match subtitles::stage(&path, &src, &current, &actual, &j, automatic) {
        Err(e) if automatic && !temporary(e) && identity(&path)? == prior => {
            return Ok(rejected_video(st, k, e));
        }
        result => result?,
    };
    verify_replacement(op, &j, &src, &checked)?;
    delivery::mark_movie(&show, tmp.as_file());
    let new = disk::replace_staged(tmp, &path, &prior, &backup)?;
    cleanup::published(st, &j, library_kind, json!([&src, checked, &path, new]));
    let outcome = if automatic {
        finish(st, k, "已升级", true)
    } else {
        json!({"changed":true})
    };
    record(st, k, &prior, new, tag, false);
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
pub fn command(service: &Acquisition, st: &mut Value, b: &Value) -> Result<Value> {
    let op = s(&b["op"]);
    if op == "plan" {
        return plan(st, b);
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
            if st["_upgrades"][k].is_null() {
                st["_quality"]["manual"][k] = json!(label(&b["_movie"]))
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
            match operate(service, st, b) {
                Ok(v) => Ok(v),
                Err(reason) if st["_upgrades"][k].is_object() => {
                    let job = &mut st["_upgrades"][k];
                    if job["_xl"].is_object()
                        && job["_xl"]["id"].is_null()
                        && reason == xunlei::ERROR
                    {
                        // An accepted request may still be in flight. Retain the idempotency key.
                        job["state"] = json!("等待迅雷确认");
                        st["_quality"]["retry"][k] = json!(now() + 300);
                        return Ok(json!({}));
                    }
                    let retries = num(&job["verificationRetries"]);
                    if retries < 3 && (job["state"] != "待核验" || temporary(reason)) {
                        job["verificationRetries"] = json!(retries + 1);
                        st["_quality"]["retry"][k] = json!(now() + 300);
                        return Ok(json!({"waiting":true}));
                    }
                    if target(&b["_movie"]).is_ok_and(|(_, fp, _)| {
                        fp == job["original"] && b["_movie"]["ref"] == job["ref"]
                    }) {
                        if job["state"] == "待核验" {
                            cleanup::enqueue(st, k, false);
                        } else if job["state"] == "下载中" || job["_xl"]["id"].is_string() {
                            cleanup::abandon(st, k);
                        }
                    }
                    Ok(finish(st, k, &failure(reason), false))
                }
                Err(reason) => {
                    st["_quality"]["errors"][k] = json!(reason);
                    Ok(finish(st, k, "资源检查失败", false))
                }
            }
        }
        _ => operate(service, st, b),
    }
}

#[cfg(test)]
#[path = "../tests/unit/quality/tests.rs"]
mod tests;
