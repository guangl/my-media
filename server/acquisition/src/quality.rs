//! Catalogue-bound quality checks and recoverable replacements.
use crate::{
    Acquisition, Result,
    delivery::{self, identity, probe},
    downloads::{self, Qb},
    entries, feeds, id, merge, model, now, num, project, releases, remove, rows, s,
};
use media_organizer_core::disk::delivery as disk;
use regex::Regex;
#[cfg(not(test))]
use rustix::fs::statvfs;
use serde_json::{Value, json};
use std::path::{Component, Path, PathBuf};
#[cfg(test)]
use tests::statvfs;

pub(crate) mod cleanup;
pub(crate) mod failover;
mod subtitles;

pub fn public(job: &Value) -> Value {
    let mut v = project(
        job,
        &[
            "tag", "movieId", "at", "title", "state", "progress", "speed", "version",
        ],
    );
    if job["phase"].is_string() {
        v["state"] = job["phase"].clone()
    }
    v
}
pub fn snapshot(st: &Value, out: &mut Value) {
    let jobs = &st["_upgrades"];
    let queue = &st["_quality"];
    let mut upgrades: Vec<_> = entries(jobs).map(|(_, j)| public(j)).collect();
    for (k, title) in entries(&queue["manual"]).filter(|(k, _)| jobs[*k].is_null()) {
        let state = if queue["switch"][k].is_object() {
            "换源重试"
        } else {
            "排队检查"
        };
        upgrades.push(json!({"movieId":k,"title":title,"at":0,"tag":format!("queued-{k}"),"state":state,"progress":0,"speed":0,"version":{"title":""}}))
    }
    upgrades.extend(
        rows(&queue["recent"])
            .iter()
            .filter(|x| {
                jobs[s(&x["movieId"])].is_null() && queue["manual"][s(&x["movieId"])].is_null()
            })
            .cloned(),
    );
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
        out["qualityScan"] = json!({"month":queue["month"],"total":num(&queue["checked"])+remaining.len()as i64,"checked":num(&queue["checked"])+pending,"pending":pending,"upgraded":num(&queue["upgraded"]),"failed":num(&queue["failed"])})
    }
}
pub fn update(j: &mut Value, tasks: &[Value]) -> Result<Option<Value>> {
    let t = downloads::task(tasks, j)?.cloned();
    if let Some(t) = &t {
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
            json!({"month":b["month"],"remaining":ids,"checked":0,"upgraded":0,"failed":0,"later":{}}),
        )
    }
    let time = now();
    if let Some((k, _)) = entries(&jobs)
        .filter(|(k, _)| num(&q["retry"][*k]) <= time)
        .min_by_key(|(k, _)| num(&q["retry"][*k]))
    {
        return Ok(json!({"itemId":k}));
    }
    for k in entries(&q["manual"])
        .chain(entries(&q["later"]))
        .map(|(k, _)| k.as_str())
        .chain(rows(&q["remaining"]).iter().map(s))
    {
        if jobs[k].is_null()
            && (entries(&jobs).next().is_none() || q["later"][k].is_null())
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
    let title = crate::catalog::first(&[&q["manual"][k], &job["title"], &q["active"]]).to_string();
    if q["manual"][k].is_string() || job.is_object() || changed {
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
        recent.insert(0,json!({"movieId":k,"title":title,"tag":format!("result-{k}"),"at":now(),"state":reason,"progress":i64::from(changed),"speed":0,"version":{"title":release}}));
        recent.truncate(50);
        q["recent"] = json!(recent)
    }
    for field in ["later", "manual", "retry", "switch"] {
        if q[field].is_object() {
            remove(&mut q[field], k)
        }
    }
    if rows(&q["remaining"]).contains(&json!(k)) {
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
fn safe(old: &Value, new: &Value, j: &Value, automatic: bool) -> Result<()> {
    let duration = old["duration"].as_f64().unwrap_or_default();
    if (duration - new["duration"].as_f64().unwrap_or_default()).abs() > (duration * 0.01).min(60.0)
        || num(&new["width"]) < num(&old["width"])
        || num(&new["height"]) < num(&old["height"])
    {
        return Err("时长差异过大或分辨率降低，已保留原版");
    }
    if automatic {
        let hdr = |v: &Value| matches!(s(&v["color"]), "HLG" | "HDR PQ");
        if hdr(old) && !hdr(new)
            || num(&new["channels"]) < num(&old["channels"])
            || rows(&old["languages"])
                .iter()
                .any(|x| x != "und" && !rows(&new["languages"]).contains(x))
        {
            return Err("动态范围或音轨降级，保留原版");
        }
        if new["height"] == old["height"]
            && ((num(&new["bitrate"]) as f64) < num(&old["bitrate"]) as f64 * 1.35
                || new["codec"] != old["codec"] && j["version"]["medium"] != "BDRemux")
        {
            return Err("实测未确认画质提升，保留原版");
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
fn best_version<'a>(options: &'a [Value], current: &Value) -> Option<&'a Value> {
    let codec = match s(&current["codec"]) {
        "H264" => "AVC",
        other => other,
    };
    options
        .iter()
        .filter(|v| {
            v["seeders"] != 0
                && (num(&v["height"]) > num(&current["height"])
                    || v["height"] == current["height"]
                        && num(&v["size"]) as f64 >= num(&current["size"]) as f64 * 1.35
                        && (matches!(s(&v["medium"]), "BDRemux" | "蓝光")
                            || !codec.is_empty() && v["codec"] == codec))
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

fn check_space(folder: &Path, size: u64) -> Result<()> {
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
        let anime = show["kind"] == "anime";
        let (list, errors) = if anime {
            feeds::releases(service, &show)
        } else {
            match crate::search(st, &mut show) {
                Ok(rows) => (rows, vec![]),
                Err(e) => (vec![], vec![e.to_owned()]),
            }
        };
        let mut options = vec![];
        let mut records = vec![];
        let until = now() + 900;
        for r in list {
            if (if anime {
                num(&r["ep"]) != n
            } else {
                releases::number(&show, s(&r["title"])) != Some(n)
            }) || model::matches(
                "(?i)upscale|esrgan|extended|director.s.cut|补帧|插帧|画质增强|删减|加长|剪辑",
                s(&r["title"]),
            ) {
                continue;
            }
            let mut version = describe(
                &r,
                &current,
                if anime { "AniBT" } else { releases::label() },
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
                continue;
            }
            let choice = id();
            records.push((choice.clone(),json!({"until":until,"movie":item,"url":r["url"],"version":version,"english":show["_english"]})));
            version["choice"] = json!(choice);
            options.push(version);
            if options.len() >= 150 {
                break;
            }
        }
        cache_choices(service, records);
        if !automatic {
            return Ok(json!({"current":current,"versions":options,"errors":errors}));
        }
        let previous = s(&switching["reason"]).to_owned();
        while let Some(best) = best_version(&options, &current) {
            if entries(&st["_upgrades"]).next().is_some() {
                st["_quality"]["later"][k] = json!(true);
                return Ok(json!({}));
            }
            for folder in [
                path.parent().unwrap().to_path_buf(),
                delivery::root("stage")?,
            ] {
                check_space(&folder, best["size"].as_u64().unwrap_or(0))?;
            }
            let choice = best["choice"].clone();
            match operate(
                service,
                st,
                &json!({"op":"download","choice":choice,"_movie":item}),
            ) {
                Err(downloads::DUPLICATE) => options.retain(|v| v["choice"] != choice),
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
        let qb = Qb::connect(15)?;
        let mut job = json!({"movieId":k,"title":label(item),"n":n,"number":n,"version":choice["version"],"original":prior,"ref":item["ref"],"url":choice["url"],"english":choice["english"]});
        downloads::selection::bind(&mut job, &show);
        qb.submit(service, st, k, job, &qb.tasks()?)?;
        merge(
            &mut st["_quality"],
            json!({"active":label(item),"owner":k,"release":choice["version"]["title"]}),
        );
        return Ok(json!({"current":current,"job":public(&st["_upgrades"][k])}));
    }
    if !j.is_object() || !automatic && op != "status" && b["tag"] != j["tag"] {
        return Err("任务已变化或调度已暂停，请刷新后重试");
    }
    let qb = Qb::connect(15)?;
    let t = update(&mut j, &qb.tasks()?)?;
    st["_upgrades"][k] = j.clone();
    if op == "cancel" {
        if let Some(t) = t {
            qb.action("delete", &t)?
        }
        remove(&mut st["_upgrades"], k);
        for field in ["manual", "retry", "later", "switch"] {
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
    if automatic
        && let Some(task) = t.as_ref()
        && failover::stalled(service, st, &qb, k, task)?
    {
        return Ok(failover::reject(st, k, "下载停滞，已暂停该版本"));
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
            let waiting = entries(&st["_upgrades"]).count() == 1
                && entries(&st["_quality"]["manual"])
                    .all(|(key, _)| key == k || st["_quality"]["later"][key] == true);
            return Ok(json!({"waiting":waiting}));
        }
        return Err("下载尚未完成");
    }
    show["_english"] = j["english"].clone();
    j["n"] = json!(n);
    let verify = || {
        let (src, _) = delivery::candidate(&show, &j)?;
        let checked = identity(&src)?;
        let actual = probe(&src)?;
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
        "defer" if b["busy"] == true => {
            st["_quality"]["retry"][k] = json!(now() + 600);
            Ok(json!({}))
        }
        "defer" => Ok(finish(st, k, "文件不可用", false)),
        "upgrade" => {
            if st["_upgrades"][k].is_null() {
                st["_quality"]["manual"][k] = json!(label(&b["_movie"]))
            }
            Ok(json!({"queued":true}))
        }
        "advance" => {
            if st["_upgrades"][k].is_null()
                && st["_quality"]["manual"][k].is_null()
                && !rows(&st["_quality"]["remaining"]).contains(&json!(k))
            {
                return Ok(json!({}));
            }
            match operate(service, st, b) {
                Ok(v) => Ok(v),
                Err(reason) if st["_upgrades"][k].is_object() => {
                    let job = &mut st["_upgrades"][k];
                    let retries = num(&job["verificationRetries"]);
                    if retries < 3 && (job["state"] != "待核验" || temporary(reason)) {
                        job["verificationRetries"] = json!(retries + 1);
                        st["_quality"]["retry"][k] = json!(now() + 300);
                        return Ok(json!({"waiting":true}));
                    }
                    if job["state"] == "待核验"
                        && target(&b["_movie"]).is_ok_and(|(_, fp, _)| {
                            fp == job["original"] && b["_movie"]["ref"] == job["ref"]
                        })
                    {
                        cleanup::enqueue(st, k, false);
                    }
                    Ok(finish(st, k, &failure(reason), false))
                }
                Err(_) => Ok(finish(st, k, "资源检查失败", false)),
            }
        }
        _ => operate(service, st, b),
    }
}

#[cfg(test)]
#[path = "../tests/unit/quality/tests.rs"]
mod tests;
