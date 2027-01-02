//! A single subscription's local season numbers. Never infer playback from inventory.
use crate::{anime::episode_offset, entries, model::upcoming, num, rows, s};
use mymedia_subscriptions::model::single_special;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
#[path = "../../../tests/unit/snapshot/episodes/tests.rs"]
mod tests;

pub(super) fn detail(st: &Value, key: &str) -> Value {
    let show = &st["shows"][key];
    let info = &st["status"][key];
    let movie = show["kind"] == "movie";
    let anime = show["kind"] == "anime";
    let offset = if anime { episode_offset(show) } else { 0 };
    let aired: BTreeSet<_> = rows(&info["aired"])
        .iter()
        .map(|n| num(n).saturating_add(offset))
        .collect();
    let have: BTreeSet<_> = rows(&info["have"]).iter().map(num).collect();
    let gaps: BTreeSet<_> = rows(&info["gaps"]).iter().map(num).collect();
    let total = if movie {
        1
    } else {
        num(&show["total"])
            .max(num(&info["displayTotal"]))
            .min(5000)
    };
    let mut numbers: BTreeSet<_> = if single_special(show) {
        BTreeSet::from([num(&show["start"])])
    } else {
        (1..=total).collect()
    };
    numbers.extend(aired.iter().chain(&have).chain(&gaps).copied());
    let mut jobs = BTreeMap::new();
    for (tag, job) in entries(&st["jobs"]).filter(|(_, j)| {
        j["key"] == key && (j["kind"] == show["kind"] || anime && j.get("kind").is_none())
    }) {
        let n = num(&job["n"]);
        if n <= 0 || n > 5000 || job["tag"] != *tag {
            continue;
        }
        if job["_pack"].is_object() && crate::model::active(job) {
            for ep in rows(&job["_episodes"])
                .iter()
                .map(num)
                .filter(|ep| (1..=5000).contains(ep))
            {
                numbers.insert(ep);
                jobs.entry(ep).or_insert(((false, 0), job));
            }
        }
        numbers.insert(n);
        let rank = (super::receipt(st, tag, job).is_some(), num(&job["at"]));
        if jobs.get(&n).is_none_or(|(old, _)| rank > *old) {
            jobs.insert(n, (rank, job));
        }
    }
    let errors = rows(&info["errors"]);
    let decisions = rows(&info["decisions"]);
    let mut episodes = vec![];
    for n in numbers.into_iter().filter(|n| (1..=5000).contains(n)) {
        let job = jobs.get(&n).map_or(&Value::Null, |(_, j)| *j);
        let rejected = decisions
            .iter()
            .find(|r| r["n"] == n && r["reason"] != "选中");
        let (status, reason) = match s(&job["state"]) {
            "完成" => ("已交付", "等待媒体库核验"),
            "异常" => ("需处理", s(&job["error"])),
            "待核验" | "校验中" | "核验文件" | "checkingUP" | "checkingDL"
            | "checkingResumeData" => ("校验中", "核对文件完整性"),
            "等待入库" | "stalledUP" | "uploading" | "queuedUP" | "forcedUP" | "pausedUP"
            | "stoppedUP" => ("等待入库", "尚未确认交付"),
            "已暂停" | "暂停" | "pausedDL" | "stoppedDL" => ("已暂停", "请在下载任务中查看"),
            "downloading" | "forcedDL" | "stalledDL" | "metaDL" | "queuedDL" | "等待下载器" => {
                ("下载中", "等待下载完成")
            }
            "下载中" | "提交中" | "等待下载器确认" | "等待迅雷确认" => {
                ("下载中", s(&job["state"]))
            }
            _ if have.contains(&n) => ("待确认", "已有文件，缺少可核验的交付回执"),
            _ if rows(&show["skip"]).contains(&json!(n)) => ("已忽略", "已按订阅设置跳过"),
            _ if movie && upcoming(&show["releaseDate"]) => ("待发行", s(&show["releaseDate"])),
            _ if show["enabled"] == false => ("已暂停", "恢复订阅后继续检查"),
            _ if !errors.is_empty() && (movie || gaps.contains(&n) || aired.is_empty()) => {
                let message = s(&errors[0]);
                let label = if message.contains("下载器") || message.contains("迅雷") {
                    "下载器不可用"
                } else if message.contains("磁盘")
                    || message.contains("目录")
                    || message.contains("挂载")
                {
                    "存储不可用"
                } else {
                    "来源暂不可用"
                };
                (label, message)
            }
            _ if !movie && !aired.contains(&n) && !gaps.contains(&n) && !aired.is_empty() => {
                ("未播", "尚未确认播出")
            }
            _ if !movie && !aired.contains(&n) && !gaps.contains(&n) => {
                ("待确认", "等待核对播出信息")
            }
            _ if rejected.is_some() => ("等待合格资源", s(&rejected.unwrap()["reason"])),
            _ if num(&info["at"]) == 0 => ("待确认", "等待首次检查"),
            _ => ("等待合格资源", "本次检索暂无匹配结果"),
        };
        episodes.push(json!({"number":n,"status":status,"reason":reason,"tag":job["tag"]}));
    }
    let specials: Vec<_> = decisions
        .iter()
        .filter(|r| s(&r["reason"]).contains("特别篇"))
        .filter_map(|r| r["title"].as_str())
        .collect();
    let checked = num(&info["at"]);
    let discovery_delay = decisions
        .iter()
        .filter(|entry| entry["accepted"] == true)
        .filter_map(|entry| entry["at"].as_i64())
        .filter(|&at| at > 0 && at <= checked)
        .max()
        .map(|at| checked - at);
    let next = if show["enabled"] != true || st["live"] != true {
        None
    } else {
        info["retryAt"].as_i64().or_else(|| {
            (checked > 0).then(|| checked.saturating_add(num(&st["interval"]).clamp(1, 1440) * 60))
        })
    };
    json!({"key":key,"episodes":episodes,"specials":specials,"retryAt":next,"checkedAt":checked,
        "discoveryDelay":discovery_delay,"matches":decisions.len(),"accepted":decisions.iter().filter(|r|r["accepted"]==true).count(),
        "acquired":jobs.values().filter(|(_,j)| j["state"]=="完成").count(),
        "canBackfill":!movie && st["live"]==true && show["enabled"]==true && errors.is_empty() &&
            !gaps.is_empty() && crate::model::busy(st,key).is_empty() && info["backfillPending"]!=true})
}
