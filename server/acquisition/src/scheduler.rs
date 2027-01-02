use crate::{
    Acquisition, Result,
    anime::{AnimeGuide, episode_offset, release_number},
    commands::event,
    delivery, discovery,
    downloads::{self, Qb},
    entries, feeds, merge,
    model::{active, busy, upcoming},
    notifications, now, num, people, project, quality, releases, rows, s, var,
};
use mymedia_subscriptions::model::single_special;
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

pub struct Review {
    pub info: Value,
    pub public: Vec<Value>,
    pub picks: BTreeMap<i64, Value>,
    total: i64,
    seen: Value,
}
fn subtitle_preference(v: &Value) -> u8 {
    static CHINESE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)简中|繁中|中文字幕|中日双语|简繁|繁简|簡繁|繁簡|简体|繁体|簡體|繁體|(?:^|[^a-z])(?:chs|cht|zh[-_](?:cn|tw|hans|hant))(?:$|[^a-z])").unwrap()
    });
    static FOREIGN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\[(?:en|eng|english|multi[- ]?sub)\]").unwrap());
    let title = s(&v["title"]);
    let label = s(&v["subtitle"]);
    if CHINESE.is_match(title) || CHINESE.is_match(label) {
        2
    } else {
        u8::from(FOREIGN.is_match(title) || matches!(label, "en" | "eng" | "英文"))
    }
}
fn priority(v: &Value, anime: bool) -> (bool, i64, u8, i64, i64) {
    (
        num(&v["seeders"]) > 0,
        releases::height(s(&v["title"])),
        if anime { subtitle_preference(v) } else { 0 },
        num(&v["score"]),
        num(&v["seeders"]),
    )
}
fn decide(
    v: &Value,
    r: &mut Value,
    n: i64,
    local: bool,
    busy: bool,
    old: &Value,
    seen: &mut Value,
) -> Result<()> {
    let anime = v["kind"] == "anime";
    if n <= 0 || n > 5000 {
        return Err("待确认集数或特别篇");
    }
    if rows(&v["skip"]).contains(&json!(n)) {
        return Err("已忽略");
    }
    if busy {
        return Err("已有下载任务");
    }
    if local && (!anime || v["upgrade"] != true || rows(&v["locked"]).contains(&json!(n))) {
        return Err("已入库");
    }
    if r["seeders"] == 0 {
        return Err("暂无做种");
    }
    if anime {
        let score = releases::anime_score(v, r)?;
        r["score"] = json!(score);
        if local {
            if old.is_null() {
                return Err("旧版本质量未知，保留");
            }
            if num(&v["ceiling"]) > 0 && num(&old["score"]) / 1000000 >= num(&v["ceiling"]) {
                return Err("已达目标质量");
            }
            if score <= num(&old["score"]) || old["url"] == r["url"] {
                return Err("未达到升级条件");
            }
        }
        if num(&r["index"]) > 0 {
            let first = &mut seen[n.to_string()];
            if first.is_null() {
                *first = json!(now())
            }
            if now() - num(first) < num(&v["wait"]) * 3600 {
                return Err("等待首选来源");
            }
        }
    }
    Ok(())
}
fn expected_episodes(show: &Value, previous: &Value, latest: i64, end: i64) -> BTreeSet<i64> {
    let start = num(&show["start"]).max(1);
    let range = start..=end.min(5000);
    let offset = episode_offset(show);
    let raw = rows(&previous["aired"]);
    let mut expected = (start..=latest.min(*range.end())).collect::<BTreeSet<_>>();
    expected.extend(
        raw.iter()
            .map(num)
            .filter(|n| (1..=5000).contains(n))
            .map(|n| n.saturating_add(offset))
            .filter(|n| range.contains(n)),
    );
    // Older snapshots mixed absolute numbers into gaps. Rebuild those entries
    // from the source above, but keep genuine gaps after an RSS item expires.
    expected.extend(
        rows(&previous["gaps"])
            .iter()
            .filter(|n| match previous["gapOffset"].as_i64() {
                Some(old) => old == offset,
                None => offset == 0 || !raw.contains(n),
            })
            .map(num)
            .filter(|n| range.contains(n)),
    );
    expected
}

pub fn review(service: &Acquisition, st: &Value, key: &str, v: &Value) -> Result<Review> {
    let mut show = v.clone();
    let anime = v["kind"] == "anime";
    let mut have = if service.preview
        || !anime
            && st["history"][key].is_null()
            && st["status"][key].is_null()
            && v["_exclude"].is_null()
    {
        BTreeSet::new()
    } else {
        delivery::inventory(v)?
    };
    if !anime {
        for (ep, receipt) in entries(&st["history"][key]) {
            if let Ok(n) = ep.parse::<i64>()
                && (service.preview
                    || have.contains(&n)
                    || delivery::present(s(&v["kind"]), receipt)?
                    || (service.relocated)(receipt)?)
            {
                have.insert(n);
            }
        }
    } else if service.preview {
        for file in rows(&st["inventory"][format!("{}/{}", s(&v["title"]), v["season"])]) {
            if let Some((sn, n)) = releases::episode(s(file))
                && sn == num(&v["season"])
            {
                have.insert(n);
            }
        }
    }
    let busy = busy(st, key);
    let mut total = num(&v["total"]);
    let mut errors = vec![];
    let mut warnings = vec![];
    let mut aired = BTreeSet::new();
    if v["kind"] == "series" {
        match discovery::season(v) {
            Ok((count, episodes)) => {
                total = count;
                aired = episodes;
                show["total"] = json!(total)
            }
            Err(_) => errors.push("无法核实该季已播集数，稍后再试".to_string()),
        }
    }
    let known =
        |n: &i64| have.contains(n) || busy.contains(n) || rows(&v["skip"]).contains(&json!(n));
    // A previous feed outage must not force another fetch after inventory is complete.
    let mut data = if anime && !service.preview && inventory_complete(v, &st["status"][key], &have)
    {
        vec![]
    } else if anime {
        let report = feeds::report(service, v);
        errors.extend(report.errors);
        warnings = report.warnings;
        report.items
    } else if upcoming(&v["releaseDate"])
        || if v["kind"] == "series" {
            aired.iter().all(known)
        } else {
            known(&1)
        }
    {
        vec![]
    } else {
        crate::search(st, &mut show).unwrap_or_else(|e| {
            errors.push(e.to_string());
            vec![]
        })
    };
    if var("VIDEO_INTERNET_ARCHIVE") == "1"
        && v["_exclude"].is_null()
        && (v["kind"] == "movie" && !known(&1)
            || v["kind"] == "series" && aired.iter().any(|n| !known(n)))
        && data.iter().all(|r| r["seeders"] == 0)
    {
        let mut archive_show = show.clone();
        archive_show["_discTarget"] = json!(aired.iter().find(|n| !known(n)));
        match crate::archive::search(&archive_show) {
            Ok(extra) if !extra.is_empty() => {
                data.extend(extra);
                errors.clear()
            }
            Err(e) => errors.push(e.into()),
            _ => {}
        }
    }
    let mut candidates: Vec<Value> = vec![];
    let mut selected = BTreeMap::<i64, usize>::new();
    let mut seen = st["seen"][key].clone();
    if !seen.is_object() {
        seen = json!({})
    }
    let mut latest = 0;
    for mut r in data {
        if rows(&v["_exclude"])
            .iter()
            .any(|x| downloads::magnet(s(&r["url"])).as_deref() == x.as_str())
        {
            continue;
        }
        let n = if anime {
            let n = release_number(v, &r);
            if single_special(v) {
                // File selection must not accept S00E01 as a second spelling
                // of the RSS subject's first and only episode.
                r["ep"] = json!(n);
            }
            n
        } else {
            let Some(n) = (if r["_file"].is_object() {
                r["n"].as_i64()
            } else {
                releases::number(&show, s(&r["title"]))
            }) else {
                continue;
            };
            n
        };
        if downloads::rejected(
            st,
            key,
            n,
            s(&r["url"]),
            downloads::magnet(s(&r["url"])).as_deref(),
        ) {
            continue;
        }
        r["n"] = json!(n);
        if r["score"].is_null() {
            r["score"] = json!(releases::rank(s(&r["title"])))
        }
        let mut reason = decide(
            v,
            &mut r,
            n,
            have.contains(&n),
            busy.contains(&n),
            &st["history"][key][n.to_string()],
            &mut seen,
        )
        .err()
        .unwrap_or("");
        if anime
            && n > 0
            && n <= 5000
            && !matches!(reason, "超出范围或已忽略" | "待确认集数或特别篇")
        {
            latest = latest.max(n)
        }
        if v["kind"] == "series" && !aired.contains(&n) {
            reason = "未确认播出"
        }
        if reason.is_empty() {
            if let Some(&previous) = selected.get(&n) {
                if priority(&r, anime) > priority(&candidates[previous], anime) {
                    candidates[previous]["reason"] = json!("有更优版本")
                } else {
                    reason = "有更优版本"
                }
            }
            if reason.is_empty() {
                selected.insert(n, candidates.len());
            }
        }
        r["reason"] = json!(reason);
        candidates.push(r)
    }
    let mut picks = BTreeMap::new();
    for (n, i) in selected {
        let mut row = candidates[i].clone();
        if show["_english"].is_string() {
            row["_movieLabel"] = json!([show["ref"], show["year"], show["_english"]])
        }
        picks.insert(n, row);
    }
    if anime {
        let end = if num(&v["end"]) > 0 {
            num(&v["end"])
        } else if total > 0 {
            total
        } else {
            5000
        };
        aired = expected_episodes(v, &st["status"][key], latest, end);
    }
    if v["kind"] == "series"
        && crate::season_packs::enabled()
        && picks.is_empty()
        && (2..=100).contains(&total)
        && have.is_empty()
        && busy.is_empty()
        && rows(&v["skip"]).is_empty()
        && v["_exclude"].is_null()
        && aired.iter().copied().eq(1..=total)
    {
        match crate::season_packs::search(&show) {
            Ok(Some(row)) => {
                errors.clear();
                candidates.push(row.clone());
                picks.insert(1, row);
            }
            Err(e) => errors.push(e.to_string()),
            Ok(None) => {}
        }
    }
    let gaps: Vec<_> = aired.iter().filter(|n| !known(n)).copied().collect();
    let fields = &["title", "reason", "n"];
    let public: Vec<_> = candidates
        .iter()
        .map(|r| if anime { r.clone() } else { project(r, fields) })
        .collect();
    let decisions: Vec<_> = candidates
        .iter()
        .filter(|_| v["kind"] != "av")
        .take(100)
        .map(|r| {
            let mut row = project(r, fields);
            if let Some(at) = r["published"].as_i64().filter(|at| *at > 0) {
                row["at"] = json!(at);
            }
            row["accepted"] = json!(r["reason"] == "" || r["reason"] == "有更优版本");
            if row["reason"] == "" {
                row["reason"] = json!("选中")
            }
            row
        })
        .collect();
    let mut info =
        json!({"at":now(),"errors":errors,"have":have,"gaps":gaps,"decisions":decisions});
    if !warnings.is_empty() {
        info["warnings"] = json!(warnings);
    }
    if anime && episode_offset(v) != 0 {
        info["gapOffset"] = json!(episode_offset(v));
    }
    if !anime {
        merge(
            &mut info,
            json!({"available":have.contains(&1),"aired":aired,"selected":!picks.is_empty(),"metadata":if v["kind"]=="series"{now()}else{0}}),
        );
        if service.preview {
            info["matches"] = json!(picks.keys().collect::<Vec<_>>())
        }
    } else if service.preview {
        info["gaps"] = json!(picks.keys().collect::<Vec<_>>())
    }
    Ok(Review {
        info,
        public,
        picks,
        total,
        seen,
    })
}
fn store_review(st: &mut Value, key: &str, info: Value) {
    if st["shows"][key]["kind"] == "anime" {
        for (field, label) in [("warnings", "来源警告"), ("errors", "来源检查失败")] {
            for reason in rows(&info[field]) {
                if !rows(&st["status"][key][field]).contains(reason) {
                    event(st, key, &format!("{label} · {}", s(reason)), false);
                }
            }
        }
    }
    st["status"][key] = info;
}
pub fn preview(service: &Acquisition, key: &str) -> Result<Value> {
    for (k, v) in entries(&service.read()["shows"])
        .filter(|(k, v)| (key.is_empty() || *k == key) && v["enabled"] == true)
    {
        let r = review(service, &service.read(), k, v)?;
        let _guard = service.subscriptions.lock().unwrap();
        let mut st = service.read();
        if st["shows"][k] == *v {
            store_review(&mut st, k, r.info);
            st["shows"][k]["total"] = json!(r.total);
            service.save_subscriptions(&st)?
        }
    }
    Ok(json!({"ok":true}))
}
fn complete(v: &Value, info: &Value, have: &BTreeSet<i64>) -> bool {
    rows(&info["errors"]).is_empty() && inventory_complete(v, info, have)
}

fn inventory_complete(v: &Value, info: &Value, have: &BTreeSet<i64>) -> bool {
    if v["upgrade"] == true || v["renew"] == true {
        return false;
    }
    let end = num(&v["end"]);
    let total = num(&v["total"]);
    if v["kind"] == "anime" && end == 0 {
        return (1..=5000).contains(&total)
            && info["confirmedTotal"] == total
            && have.iter().copied().eq(1..=total);
    }
    // Explicit ranges and non-anime subscriptions retain their original rules.
    let end = if end > 0 { end } else { total };
    end > 0
        && have.contains(&end)
        && (num(&v["start"]).max(1)..=end)
            .all(|n| have.contains(&n) || rows(&v["skip"]).contains(&json!(n)))
}

fn finish(st: &mut Value, k: &str) {
    let v = &st["shows"][k];
    let info = &st["status"][k];
    let have = rows(&info["have"]).iter().map(num).collect();
    if complete(v, info, &have) && busy(st, k).is_empty() {
        st["shows"][k]["enabled"] = json!(false);
        crate::remove(&mut st["status"][k], "warnings");
        merge(&mut st["status"][k], json!({"finished":true,"gaps":[]}));
        event(st, k, "已入库", true);
    }
}
fn record_receipt(st: &mut Value, key: &str, n: i64, receipt: Value) {
    let prior = &st["history"][key][n.to_string()];
    if receipt["device"].is_number()
        && receipt["identity"].is_array()
        && ["device", "identity", "path", "url"]
            .iter()
            .all(|&field| prior[field] == receipt[field])
    {
        return;
    }
    st["history"][key][n.to_string()] = receipt;
    st["shows"][key]["updated"] = json!(now());
    let info = &mut st["status"][key];
    let mut have: BTreeSet<_> = rows(&info["have"]).iter().map(num).collect();
    have.insert(n);
    info["have"] = json!(have);
    info["gaps"] = json!(
        rows(&info["gaps"])
            .iter()
            .filter(|x| !have.contains(&num(x)))
            .collect::<Vec<_>>()
    );
    info["available"] = json!(have.contains(&1));
    info["errors"] = json!([]);
    event(st, key, &format!("第 {n} 集已入库"), true)
}
// The original job remains the downloader owner. If its episode finishes
// early, make that episode a completed child and point the owner at a gap.
// This keeps playback readiness and cleanup receipts independent of order.
fn completed_part(st: &mut Value, job: &Value, ep: i64, path: &Value, copies: Value) {
    let key = s(&job["key"]);
    let show = &st["shows"][key];
    let child = format!("af-{}", crate::id());
    st["jobs"][&child] = json!({
        "key": key, "tag": child, "n": ep, "kind": "series", "state": "完成",
        "progress": 1, "speed": 0, "at": now(),
        "title": format!("{} S{:02}E{ep:02}", s(&show["title"]), num(&show["season"])),
        "_parentTag": job["tag"], "url": job["url"], "path": path,
        "score": job["score"], "_copies": copies
    });
}

fn advance(
    service: &Acquisition,
    qb: &Qb,
    st: &mut Value,
    tag: &str,
    tasks: &[Value],
) -> Result<()> {
    let mut job = st["jobs"][tag].clone();
    let key = s(&job["key"]).to_owned();
    let mut v = st["shows"][&key].clone();
    if v.is_null()
        || job["tag"] != tag
        || job["_swap"].is_object()
        || job["_disc"] == true && !job["_file"].is_object()
    {
        return Err("请先重新核对下载文件");
    }
    let xl;
    let t = if job["_xl"].is_object() {
        xl = match crate::xunlei::receipt(&mut job) {
            Ok(receipt) => receipt,
            // A timed-out create can be conclusively refused on a later poll.
            Err(crate::xunlei::FAILED) if qb.available() && crate::recovery::missing(st, &job) => {
                let hash = s(&job["_expected"]);
                if downloads::contains_hash(tasks, hash) {
                    return Err(downloads::DUPLICATE);
                }
                let mut next =
                    crate::recovery::same_release(st, &job).ok_or(downloads::DUPLICATE)?;
                crate::season_packs::check_submission(&next, hash)?;
                merge(
                    &mut next,
                    json!({"tag":tag,"key":key,"kind":job["kind"],"_expected":hash,"at":now(),"state":"等待下载器确认","progress":0,"speed":0,"previousTransfer":crate::xunlei::FAILED}),
                );
                st["jobs"][tag] = next;
                service.save_subscriptions(st)?;
                return qb.add(&st["jobs"][tag], None, false);
            }
            Err(error) => {
                merge(
                    &mut job,
                    json!({"state":"等待下载器","speed":0,"error":error}),
                );
                st["jobs"][tag] = job;
                return Ok(());
            }
        };
        &xl
    } else if let Some(t) = downloads::task(tasks, &job)? {
        t
    } else {
        if now().saturating_sub(num(&job["at"])) > 180 {
            return Err("下载器暂未返回任务，等待原回执");
        }
        return Ok(());
    };
    if downloads::selection::ready(&job, t) {
        if downloads::selection::prepare(qb, &mut job)? {
            merge(&mut job, json!({"state":"等待下载器","error":""}));
            st["jobs"][tag] = job;
            service.save_subscriptions(st)?;
            qb.action("start", t)?;
        }
        return Ok(());
    }
    if job["_selecting"] == true {
        if !crate::archive::prepare(qb, &job, t)? {
            return Ok(());
        }
        crate::remove(&mut job, "_selecting");
        job["state"] = json!("等待下载器");
        st["jobs"][tag] = job;
        service.save_subscriptions(st)?;
        return qb.action("start", t);
    }
    merge(
        &mut job,
        json!({"hash":t["hash"],"progress":t["progress"],"state":t["state"],"speed":num(&t["dlspeed"]),"error":""}),
    );
    downloads::observe_error(&mut job, t);
    let complete = downloads::completed(t);
    let mut n = num(&job["n"]);
    if job["_pack"].is_object()
        && job["_manual"] != true
        && (complete
            || matches!(s(&t["state"]), "downloading" | "forcedDL" | "stalledDL")
            || job["_xl"].is_object() && t["state"] == "error")
    {
        if v["enabled"] != true
            || !(2..=100).contains(&num(&v["total"]))
            || !rows(&v["skip"]).is_empty()
            || !rows(&st["status"][&key]["aired"])
                .iter()
                .map(num)
                .eq(1..=num(&v["total"]))
        {
            return Err("整季交付条件已变化，请核对订阅");
        }
        v["originalTitle"] = job["_pack"]["alias"].clone();
        let ready = if complete {
            BTreeSet::new()
        } else {
            crate::season_packs::ready(&v, &job, qb)?
        };
        let mut pending: Vec<_> = rows(&job["_episodes"])
            .iter()
            .map(num)
            .filter(|ep| st["history"][&key][ep.to_string()].is_null())
            .collect();
        // Resume an earlier version that saved the first receipt on the owner.
        if !pending.contains(&n) {
            if job["path"].is_null()
                || job["path"] != st["history"][&key][n.to_string()]["path"]
                || !job["_copies"].is_array()
            {
                return Err("整季交付回执不匹配");
            }
            if let Some(&next) = pending.first() {
                let copies = job["_copies"].take();
                completed_part(st, &job, n, &job["path"], copies);
                crate::remove(&mut job, "path");
                crate::remove(&mut job, "_copies");
                n = next;
                job["n"] = json!(n);
                st["jobs"][tag] = job.clone();
                service.save_subscriptions(st)?;
            } else if complete {
                job["state"] = json!("完成");
                job["speed"] = json!(0);
                quality::cleanup::delivered(st, &job);
                st["jobs"][tag] = job;
                finish(st, &key);
                return Ok(());
            }
        }
        if !complete
            && ready.contains(&n)
            && let Some(&next) = pending.iter().find(|&&ep| !ready.contains(&ep))
        {
            n = next;
            job["n"] = json!(n);
        }
        pending.retain(|&ep| ep != n && (complete || ready.contains(&ep)));
        let mut failure = None;
        for ep in pending {
            let mut part = job.clone();
            part["n"] = json!(ep);
            part["_partial"] = json!(!complete);
            let mut receipt = match delivery::install(&v, &part, &Value::Null, None) {
                Ok(receipt) => receipt,
                Err(e) => {
                    failure = Some(e);
                    continue;
                }
            };
            let copies = receipt["_copies"].take();
            crate::remove(&mut receipt, "_copies");
            completed_part(st, &job, ep, &receipt["path"], copies);
            record_receipt(st, &key, ep, receipt);
            crate::remove(&mut job, "_watch");
            st["jobs"][tag] = job.clone();
            service.save_subscriptions(st)?;
            if !complete {
                // Release the subscription lane between large copies and poll again promptly.
                let _ = service.wake.try_send(());
                return Ok(());
            }
        }
        if let Some(e) = failure {
            return Err(e);
        }
        // All requested files may be durable before the downloader reports
        // completion. Publish the last episode but defer cleanup until then.
        if !complete && ready.contains(&n) && st["history"][&key][n.to_string()].is_null() {
            let mut part = job.clone();
            part["_partial"] = json!(true);
            let mut receipt = delivery::install(&v, &part, &Value::Null, None)?;
            job["path"] = receipt["path"].clone();
            job["_copies"] = receipt["_copies"].take();
            crate::remove(&mut receipt, "_copies");
            record_receipt(st, &key, n, receipt);
            st["jobs"][tag] = job;
            return service.save_subscriptions(st);
        }
    }
    if complete && job["_manual"] != true {
        if job["_movieLabel"][0] == v["ref"] && job["_movieLabel"][1] == v["year"] {
            v["_english"] = job["_movieLabel"][2].clone()
        }
        let deliver = || {
            let prepared = if job["_file"].is_object() {
                if v["enabled"] != true || rows(&v["skip"]).contains(&job["n"]) {
                    return Err("请先核对订阅状态");
                }
                let Some(work) = delivery::prepare_archive(service, &v, &job)? else {
                    return Ok(None);
                };
                Some(work)
            } else {
                None
            };
            delivery::install(&v, &job, &st["history"][&key][n.to_string()], prepared).map(Some)
        };
        let mut receipt = match deliver() {
            Ok(None) => {
                job["state"] = json!("核验文件");
                st["jobs"][tag] = job;
                return Ok(());
            }
            Ok(Some(r)) => r,
            Err("下载目录尚未同步") => {
                if job["_stageWaitSince"].is_null() {
                    job["_stageWaitSince"] = json!(now())
                }
                if now() - num(&job["_stageWaitSince"]) > 1800 {
                    return Err("下载目录尚未同步");
                }
                job["state"] = json!("等待入库");
                st["jobs"][tag] = job;
                return Ok(());
            }
            Err("正片无法解析") if num(&job["_deliveryRetries"]) < 2 => {
                job["_deliveryRetries"] = json!(num(&job["_deliveryRetries"]) + 1);
                merge(
                    &mut job,
                    json!({"state":"核验文件","error":"正片无法解析，等待复检"}),
                );
                st["jobs"][tag] = job;
                return Ok(());
            }
            Err(reason)
                if v["enabled"] == true
                    && !job["_pack"].is_object()
                    && !rows(&v["skip"]).contains(&job["n"])
                    && !rows(&v["locked"]).contains(&job["n"])
                    && matches!(
                        reason,
                        "正片无法解析"
                            | "需要单一正片视频、有效时长和音轨"
                            | "实测视频分辨率不足，已阻止入库"
                    ) =>
            {
                st["jobs"][tag] = job;
                downloads::reject(st, tag, reason);
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        job["state"] = json!("完成");
        job["path"] = receipt["path"].clone();
        job["speed"] = json!(0);
        job["_copies"] = receipt["_copies"].take();
        crate::remove(&mut receipt, "_copies");
        record_receipt(st, &key, n, receipt);
        quality::cleanup::delivered(st, &job);
    } else if job["_xl"].is_object() && t["state"] == "error" {
        // Creation can be confirmed and fail in a single poll. Recovery must
        // see that task ID even when the initial create response was lost.
        st["jobs"][tag] = job;
        return Err(crate::xunlei::DOWNLOAD_FAILED);
    } else if matches!(s(&t["state"]), "error" | "missingFiles") {
        st["jobs"][tag] = job;
        return Err("下载器报告任务异常");
    }
    st["jobs"][tag] = job;
    if v["kind"] == "anime" {
        // A receipt cannot prove the earlier files are still on disk.
        if st["jobs"][tag]["state"] == "完成" {
            st["status"][&key]["at"] = json!(0);
        }
    } else {
        finish(st, &key);
    }
    Ok(())
}
/// A snapshot from one downloader poll, scoped to one scheduling pass.
pub struct Round {
    qb: Qb,
    tasks: Vec<Value>,
    pub published: Vec<std::path::PathBuf>,
}

/// A reviewed candidate set is inert until the host accepts it. Recheck
/// the subscription and its revision after any asynchronous preparation.
pub struct Offer {
    key: String,
    show: Value,
    status: Value,
    picks: BTreeMap<i64, Value>,
}
impl Offer {
    pub fn work(&self) -> &Value {
        &self.show
    }
    pub fn resources(&self) -> impl Iterator<Item = (i64, &str)> {
        self.picks.iter().map(|(n, r)| (*n, s(&r["url"])))
    }
}

fn no_guide(_: &Value) -> Result<Option<AnimeGuide>> {
    Ok(None)
}

impl Acquisition {
    #[cfg(test)]
    pub(crate) fn cycle(&self) -> Result<()> {
        let Some(round) = self.poll()? else {
            return Ok(());
        };
        self.recover(&round)?;
        self.discover_due(|offer| self.submit(&round, offer, None))
    }

    pub fn poll(&self) -> Result<Option<Round>> {
        if self.preview {
            return Ok(None);
        }
        let start = self.read();
        if let Some(msg) = start["outbox"][0].as_str()
            && crate::notifications::enabled()
            && notifications::notify(msg).is_ok()
        {
            let _guard = self.subscriptions.lock().unwrap();
            let mut st = self.read();
            if st["outbox"][0] == msg {
                st["outbox"].as_array_mut().unwrap().remove(0);
                self.save_subscriptions(&st)?
            }
        }
        if start["live"] != true {
            return Ok(None);
        }
        let (qb, tasks) = Qb::poll();
        let mut published = Vec::new();
        {
            let _guard = self.subscriptions.lock().unwrap();
            let mut st = self.read();
            if st["live"] != true {
                return Ok(None);
            }
            // Cleanup may remove a transfer by hash. Leave its durable receipt
            // queued while a quality operation is using the downloader.
            if let Ok(_idle) = self.transfers.try_lock() {
                quality::cleanup::tick(self, &qb, &mut st)?;
            }
            for (tag, j) in entries(&start["jobs"]).filter(|(_, j)| active(j)) {
                if st["jobs"][tag] != *j {
                    continue;
                }
                if j["_swap"].is_object() || !qb.available() && !j["_xl"].is_object() {
                    continue;
                }
                if let Err(e) = advance(self, &qb, &mut st, tag, &tasks) {
                    merge(
                        &mut st["jobs"][tag],
                        json!({"state":"异常","error":e,"speed":0}),
                    )
                }
                if st["jobs"][tag]["state"] == "完成" {
                    self.save_subscriptions(&st)?
                }
            }
            if st != self.read() {
                self.save_subscriptions(&st)?
            }
            for (key, receipts) in entries(&st["history"]) {
                for (ep, r) in entries(receipts) {
                    if r != &start["history"][key][ep] {
                        published.extend(r["path"].as_str().map(std::path::PathBuf::from));
                    }
                }
            }
        }
        // Never poll a receipt captured before a simultaneous transfer.
        if qb.available()
            && let Ok(_idle) = self.transfers.try_lock()
        {
            let mut jobs = start["_upgrades"].clone();
            if let Some(map) = jobs.as_object_mut() {
                for job in map.values_mut().filter(|job| job["_xl"].is_null()) {
                    let _ = quality::update(job, &tasks);
                }
            }
            if jobs != start["_upgrades"] {
                let _writer = self.writer.lock().map_err(|_| "订阅写入不可用")?;
                let mut current = self.read();
                if current["_upgrades"] == start["_upgrades"] {
                    current["_upgrades"] = jobs;
                    self.commit(&current)?;
                }
            }
        }
        Ok(Some(Round {
            qb,
            tasks,
            published,
        }))
    }

    pub fn recover(&self, round: &Round) -> Result<()> {
        if round.qb.available() {
            crate::recovery::tick(self, &round.qb, &round.tasks)?;
        }
        Ok(())
    }

    pub fn discover_due(&self, mut accept: impl FnMut(Offer) -> Result<()>) -> Result<()> {
        self.collect_due(&no_guide, &mut accept)
    }
    pub fn discover_with_guide(
        &self,
        guide: impl Fn(&Value) -> Result<Option<AnimeGuide>>,
        mut accept: impl FnMut(Offer) -> Result<()>,
    ) -> Result<()> {
        self.collect_due(&guide, &mut accept)
    }
    fn collect_due(
        &self,
        guide: &dyn Fn(&Value) -> Result<Option<AnimeGuide>>,
        accept: &mut dyn FnMut(Offer) -> Result<()>,
    ) -> Result<()> {
        let start = self.read();
        if self.preview || start["live"] != true {
            return Ok(());
        }
        let interval = num(&start["interval"]).clamp(1, 1440) * 60;
        let personal = self.personal.lock().unwrap().clone();
        if personal["connected"] == true
            && now() - num(&personal["at"]) >= interval
            && feeds::sync(self, &json!({})).is_err()
        {
            merge(
                &mut self.personal.lock().unwrap(),
                json!({"at":now(),"error":"个人 RSS 同步失败"}),
            )
        }
        if let Some((k, _)) = entries(&start["people"])
            .filter(|(_, v)| {
                v["enabled"] == true
                    && (self.private || v["kind"] != "av")
                    && now() - num(&v["at"]) >= interval
            })
            .min_by_key(|(_, v)| num(&v["at"]))
        {
            let _ = people::command(self, &json!({"op":"refresh","key":k}), true);
        }
        let initial = self.read();
        let mut shows = entries(&initial["shows"]).collect::<Vec<_>>();
        shows.sort_by_key(|(k, _)| initial["status"][*k]["backfillPending"] != true);
        for (k, v) in shows {
            let before = self.read();
            if self.stopping() || before["live"] != true {
                break;
            }
            let prev = &before["status"][k];
            if v["enabled"] == false
                && v["kind"] == "anime"
                && prev["finished"] != true
                && busy(&before, k).is_empty()
                && now() - num(&prev["localCheck"]) >= interval
            {
                self.refresh_local(k, v, prev)?;
                continue;
            }
            if v["enabled"] != true
                || before["shows"][k] != *v
                || upcoming(&v["releaseDate"])
                || v["kind"] == "av"
            {
                continue;
            }
            let extra = prev["backfillPending"] == true
                || !rows(&prev["gaps"]).is_empty()
                    && now() - num(&prev["backfillAt"]).max(num(&prev["at"])) >= 900;
            let retry = prev["retryAt"].as_i64().is_some_and(|t| t <= now());
            if !extra && !retry && now() - num(&prev["at"]) < interval {
                continue;
            }
            let kind = s(&v["kind"]);
            let mut show = v.clone();
            let mut meta = project(
                prev,
                &["aired", "metadata", "displayTotal", "confirmedTotal"],
            );
            let mut sequels = vec![];
            let result = delivery::guard(kind).and_then(|_| {
                if kind == "anime" {
                    let metadata = crate::anime::metadata(&mut show, &mut meta, guide);
                    sequels = if single_special(&show) {
                        metadata?
                    } else {
                        metadata.unwrap_or_default()
                    };
                    let mut updated = before.clone();
                    updated["status"][k]["confirmedTotal"] = meta["confirmedTotal"].clone();
                    merge(&mut updated["status"][k], meta.clone());
                    review(self, &updated, k, &show)
                } else {
                    review(self, &before, k, v)
                }
            });
            let _guard = self.subscriptions.lock().unwrap();
            let mut st = self.read();
            if self.stopping()
                || st["live"] != true
                || st["shows"][k] != *v
                || st["status"][k] != *prev
            {
                continue;
            }
            let mut r = match result {
                Ok(r) => r,
                Err(e) => {
                    crate::remove(&mut st["status"][k], "retryAt");
                    crate::remove(&mut st["status"][k], "warnings");
                    merge(&mut st["status"][k], json!({"at":now(),"errors":[e]}));
                    self.save_subscriptions(&st)?;
                    continue;
                }
            };
            if extra {
                r.info["backfillAt"] = json!(now());
                if now() - num(&prev["at"]) < interval {
                    r.info["at"] = prev["at"].clone();
                    r.picks.retain(|n, row| {
                        rows(&prev["gaps"]).contains(&json!(n))
                            && rows(&row["_episodes"])
                                .iter()
                                .all(|e| rows(&prev["gaps"]).contains(e))
                    });
                }
            }
            if kind == "anime" {
                merge(&mut r.info, meta);
                st["shows"][k]["image"] = show["image"].clone();
                for next in sequels {
                    if let Ok(new) = crate::model::insert(&mut st, "", next) {
                        event(&mut st, &new, "已续订下一季", true)
                    }
                }
            }
            // Keep the audit trail, but do not let a missing receipt mark
            // an episode in a fresh pack as already published.
            if kind != "anime" && busy(&st, k).is_empty() {
                let gone = entries(&st["history"][k])
                    .filter(|(ep, _)| {
                        ep.parse::<i64>()
                            .is_ok_and(|n| !rows(&r.info["have"]).contains(&json!(n)))
                    })
                    .map(|(ep, _)| ep.clone())
                    .collect::<Vec<_>>();
                for ep in gone {
                    st["_lost"][k][&ep] = st["history"][k][&ep].take();
                    crate::remove(&mut st["history"][k], &ep);
                }
            }
            store_review(&mut st, k, r.info);
            st["shows"][k]["total"] = json!(r.total);
            if kind == "anime" {
                st["seen"][k] = r.seen
            }
            finish(&mut st, k);
            self.save_subscriptions(&st)?;
            if !r.picks.is_empty() {
                let offer = Offer {
                    key: k.clone(),
                    show: st["shows"][k].clone(),
                    status: st["status"][k].clone(),
                    picks: r.picks,
                };
                drop(_guard);
                accept(offer)?;
            }
        }
        Ok(())
    }
    // Inventory reads can take time. Recheck the subscription and its jobs
    // under the writer lock before publishing the result.
    fn refresh_local(&self, k: &str, v: &Value, prev: &Value) -> Result<()> {
        if let Ok(mut have) = delivery::inventory(v) {
            let start = num(&v["start"]);
            let total = num(&v["total"]);
            let end = if num(&v["end"]) > 0 {
                num(&v["end"])
            } else {
                total
            };
            let missing = (start..=end)
                .filter(|n| !have.contains(n) && !rows(&v["skip"]).contains(&json!(n)))
                .collect::<Vec<_>>();
            let finished = complete(v, prev, &have);
            have.retain(|n| total == 0 || *n <= total || single_special(v) && *n == start);
            let _guard = self.subscriptions.lock().unwrap();
            let mut st = self.read();
            if st["live"] == true
                && st["shows"][k] == *v
                && st["status"][k] == *prev
                && busy(&st, k).is_empty()
            {
                merge(
                    &mut st["status"][k],
                    json!({"have":have,"localCheck":now(),"gaps":missing,"finished":finished}),
                );
                if finished {
                    crate::remove(&mut st["status"][k], "warnings");
                }
                self.save_subscriptions(&st)?
            }
        }
        Ok(())
    }
    // Enter the subscription lane only after preparing metadata. The library
    // and job list may have changed while public sources were queried.
    pub fn submit(&self, round: &Round, offer: Offer, metadata: Option<Value>) -> Result<()> {
        let _guard = self.subscriptions.lock().unwrap();
        let mut st = self.read();
        let Offer {
            key,
            show,
            status,
            mut picks,
        } = offer;
        if st["live"] != true || st["shows"][&key] != show || st["status"][&key] != status {
            return Ok(());
        }
        if let Some(fields) = metadata {
            for row in picks.values_mut() {
                row["_metadata"] = fields.clone();
            }
        }
        self.submit_picks(&round.qb, &mut st, &key, &show, picks, &round.tasks)
    }

    fn submit_picks(
        &self,
        qb: &Qb,
        st: &mut Value,
        k: &str,
        v: &Value,
        picks: BTreeMap<i64, Value>,
        tasks: &[Value],
    ) -> Result<()> {
        let kind = s(&v["kind"]);
        if st["shows"][k]["enabled"] != true
            || picks.is_empty()
            || kind != "anime" && !rows(&st["status"][k]["errors"]).is_empty()
        {
            return Ok(());
        }
        let have = match delivery::guard(kind).and_then(|_| delivery::inventory(v)) {
            Ok(have) => have,
            Err(e) => {
                st["status"][k]["errors"] = json!([e]);
                return self.save_subscriptions(st);
            }
        };
        // Fill missing episodes before considering replacements for episodes
        // already in the library, retaining episode order within each group.
        let mut ordered: Vec<_> = picks.into_iter().collect();
        ordered.sort_by_key(|(n, _)| have.contains(n));
        for (n, row) in ordered {
            if self.stopping() {
                break;
            }
            if row["_pack"].is_object()
                && (!have.is_empty()
                    || !busy(st, k).is_empty()
                    || entries(&st["history"][k]).next().is_some())
            {
                continue;
            }
            if busy(st, k).contains(&n) || have.contains(&n) && v["upgrade"] != true {
                continue;
            }
            let result = if crate::recovery::slots(st, tasks, qb.available()) {
                qb.submit(self, st, k, row, tasks)
            } else if kind == "anime"
                && !have.contains(&n)
                && row.get("movieId").is_none()
                && st["live"] == true
                && qb.available()
                && quality::yield_candidate(st, tasks).is_some()
                && let Ok(_idle) = self.transfers.try_lock()
            {
                qb.submit_checked(
                    &mut |state| self.save_subscriptions(state),
                    st,
                    k,
                    row,
                    tasks,
                    &|job| quality::make_room(self, qb, job),
                )
            } else {
                Err(quality::WAIT_FOR_SLOT)
            };
            if result == Err(quality::WAIT_FOR_SLOT) {
                if st["live"] == true {
                    st["status"][k]["retryAt"] = json!(now() + 30);
                    self.save_subscriptions(st)?;
                }
                break;
            }
            if let Err(e) = result {
                st["status"][k]["errors"] = json!([e]);
                if e == "等待可用下载器" || e == "迅雷拒绝任务，等待可用下载器"
                {
                    st["status"][k]["retryAt"] = json!(now() + 30);
                }
                self.save_subscriptions(st)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/unit/scheduler/tests.rs"]
mod tests;
