//! Client projections never serialize the scheduler's private checkpoints.
use crate::{
    Acquisition, downloads, entries,
    model::{self, active, upcoming},
    num, project, quality, remove, rows, s, var,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

mod episodes;

pub fn av_mode(st: &Value) -> String {
    match var("AV_SOURCE").as_str() {
        "" => "javdb-javbus".into(),
        "multi" if !var("AV_LIBRARY").is_empty() => {
            st["avSource"].as_str().unwrap_or("multi").into()
        }
        mode => mode.into(),
    }
}
// Prefer the newest failure with a public reason, then any failed task.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Activity<'a> {
    Downloading,
    Failed,
    FailedWithReason {
        at: i64,
        episode: i64,
        reason: &'a str,
    },
}

fn activity(job: &Value) -> Activity<'_> {
    if job["state"] != "异常" {
        return Activity::Downloading;
    }
    // The compact job projection withholds diagnostics from these tasks.
    if job["kind"] == "av" || job["_legacyShow"].is_object() {
        return Activity::Failed;
    }
    let reason = [s(&job["transferDetail"]).trim(), s(&job["error"]).trim()]
        .into_iter()
        .find(|text| !text.is_empty());
    match reason {
        Some(reason) => Activity::FailedWithReason {
            at: num(&job["at"]),
            episode: num(&job["n"]),
            reason,
        },
        None => Activity::Failed,
    }
}

pub(crate) fn activities(jobs: &Value) -> BTreeMap<&str, Activity<'_>> {
    let mut result = BTreeMap::new();
    for (_, job) in entries(jobs) {
        if active(job)
            && let Some(key) = job["key"].as_str()
        {
            let current = result.entry(key).or_insert(Activity::Downloading);
            *current = (*current).max(activity(job));
        }
    }
    result
}

pub(crate) fn summary(
    key: &str,
    show: &Value,
    info: &Value,
    jobs: &BTreeMap<&str, Activity<'_>>,
    preview: bool,
) -> Value {
    let kind = s(&show["kind"]);
    let (label, title) = match kind {
        "movie" if num(&show["year"]) > 0 => {
            ("电影", format!("{} ({})", s(&show["title"]), show["year"]))
        }
        "movie" => ("电影", s(&show["title"]).to_owned()),
        "series" => (
            "电视剧",
            format!("{} · 第 {} 季", s(&show["title"]), show["season"]),
        ),
        _ => ("番剧", model::name(show)),
    };
    let activity = jobs.get(key).copied();
    let gaps = rows(&info["gaps"]);
    let status = if kind == "movie"
        && show["enabled"] == true
        && activity.is_none()
        && info["finished"] != true
        && upcoming(&show["releaseDate"])
    {
        "待发行"
    } else if !rows(&info["errors"]).is_empty()
        || matches!(
            activity,
            Some(Activity::Failed | Activity::FailedWithReason { .. })
        )
    {
        "异常"
    } else if activity.is_some() {
        "下载中"
    } else if info["finished"] == true {
        "已完成"
    } else if show["enabled"] == false {
        "已暂停"
    } else if gaps.is_empty() {
        "订阅中"
    } else if info["backfillPending"] == true {
        "补齐排队中"
    } else {
        "待补齐"
    };
    let count = rows(&info["have"]).len();
    let mut total = num(&show["total"]);
    if kind == "anime"
        && total == 0
        && rows(&info["have"])
            .iter()
            .chain(gaps)
            .all(|x| num(x) <= num(&info["displayTotal"]))
    {
        total = num(&info["displayTotal"])
    }
    let progress = match kind {
        _ if info["progressLabel"].is_string() => s(&info["progressLabel"]).to_string(),
        _ if status == "待发行" => format!("{} 发行", s(&show["releaseDate"])),
        "movie" => if info["available"] == true {
            "已入库"
        } else {
            "等待入库"
        }
        .into(),
        _ if info["have"].is_null() => if kind == "series" {
            "等待检查"
        } else {
            "—"
        }
        .into(),
        _ if total > 0 => format!("{count} / {total} 集"),
        _ => format!("已入库 {count} 集"),
    };
    let mut row = json!({"id":key,"kind":kind,"typeName":label,"title":title,"image":s(&show["image"]),"progress":progress,"updated":show["updated"],"status":status,"enabled":show["enabled"]});
    if !rows(&info["warnings"]).is_empty() {
        row["warnings"] = info["warnings"].clone();
    }
    let retry = info["retryAt"].as_i64();
    if status == "异常" || retry.is_some() {
        let reason = match activity {
            Some(Activity::FailedWithReason {
                episode, reason, ..
            }) if kind != "movie" && episode > 0 => format!("第 {episode} 集 · {reason}"),
            Some(Activity::FailedWithReason { reason, .. }) => reason.to_owned(),
            _ => match rows(&info["errors"])
                .iter()
                .map(s)
                .map(str::trim)
                .find(|text| !text.is_empty())
            {
                Some("无法核实该季已播集数，稍后再试") => {
                    "暂时无法核实已播集数，已暂停本次匹配。"
                }
                Some(error) => error,
                None if status == "异常" => "未记录具体失败原因",
                None => "等待下载空位",
            }
            .to_owned(),
        };
        row["hint"] = json!(match retry {
            Some(at) => format!("{reason}，{} 秒后重新检查", (at - crate::now()).max(0)),
            None => reason,
        });
        return row;
    }
    let numbers = |n| {
        gaps.iter()
            .take(n)
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("、")
    };
    let matches = rows(&info["matches"]).len();
    if kind == "anime" {
        if matches!(status, "待补齐" | "补齐排队中") {
            row["hint"] = json!(if gaps.len() > 8 {
                format!("缺少第 {} 等 {} 集", numbers(8), gaps.len())
            } else {
                format!("缺少第 {} 集", numbers(8))
            })
        }
        return row;
    }
    let aired = rows(&info["aired"]).len();
    let hint = match status {
        "待发行" => "发行日起自动检索资源。",
        "已完成" if kind == "series" => "已按本季集数补齐。",
        "已完成" => "已确认入库，自动检查已结束。",
        "已暂停" => "恢复订阅后继续检查，已入库文件会保留。",
        "下载中" => "下载中，完成后自动入库。",
        _ if num(&info["at"]) == 0 => {
            if preview {
                "使用「模拟检查」查看匹配结果。"
            } else {
                "等待调度检查。"
            }
        }
        _ if preview && matches > 0 && kind == "series" => {
            &format!("模拟匹配到 {matches} 集，未提交下载。")
        }
        _ if preview && matches > 0 => "模拟匹配成功，未提交下载。",
        _ if kind == "series" && aired == 0 => "暂无确认已播的集数。",
        _ if kind == "series" && !gaps.is_empty() => &format!(
            "已播 {aired} 集，待补第 {}{} 集{}",
            numbers(6),
            if gaps.len() > 6 {
                format!(" 等 {}", gaps.len())
            } else {
                String::new()
            },
            if !preview && info["selected"] != true && status == "待补齐" {
                "。暂未匹配到可下载的资源，将按设置的间隔继续检查。"
            } else {
                ""
            }
        ),
        _ if kind == "series" => &format!("已跟上当前播出进度，共 {aired} 集。"),
        _ if preview => "本次模拟未找到符合条件的资源。",
        _ if info["selected"] == true => "已匹配资源，等待提交下载。",
        _ => "尚未找到符合条件的资源，将按设置的间隔继续检查。",
    };
    row["hint"] = json!(hint);
    row
}

pub(super) fn receipt(st: &Value, tag: &str, j: &Value) -> Option<[u64; 4]> {
    let key = s(&j["key"]);
    let owner = &st["shows"][key]["kind"];
    let r = &st["history"][key][j["n"].to_string()];
    // Older anime jobs inherit their kind from the subscription. A retained
    // copy manifest can supply the missing device only for the exact receipt.
    if owner == "anime" && j.get("kind").is_none_or(|kind| kind == "anime") {
        if r.get("device").is_none() {
            let mut targets = rows(&j["_copies"]).iter().filter(|copy| {
                copy[2] == r["path"]
                    && rows(&copy[3]).len() == 4
                    && rows(&copy[3])[1..] == *rows(&r["identity"])
            });
            let mut recovered = r.as_object()?.clone();
            recovered.insert("device".to_owned(), targets.next()?[3][0].clone());
            if targets.next().is_some() {
                return None;
            }
            return proof(tag, j, &Value::Object(recovered));
        }
    } else if !matches!(s(owner), "movie" | "series") || j["kind"] != *owner {
        return None;
    }
    proof(tag, j, r)
}

pub(super) fn proof(tag: &str, j: &Value, r: &Value) -> Option<[u64; 4]> {
    let parts = rows(&r["identity"]);
    if j["state"] == "完成"
        && j["tag"] == tag
        && !s(&r["path"]).is_empty()
        && j["path"] == r["path"]
        && !s(&r["url"]).is_empty()
        && j["url"] == r["url"]
        && r["device"].is_u64()
        && parts.len() == 3
        && parts.iter().all(|x| x.as_u64().is_some_and(|i| i > 0))
    {
        Some([
            r["device"].as_u64()?,
            parts[0].as_u64()?,
            parts[1].as_u64()?,
            parts[2].as_u64()?,
        ])
    } else {
        None
    }
}

impl Acquisition {
    pub fn snapshot(&self, b: &Value) -> Value {
        // Project one consistent revision. Release the read lock before any
        // downloader, provider or personal-feed operation can block a writer.
        let mut out = self.project_state(&self.revision().data, b);
        for (k, mut label) in ["movie", "series"]
            .into_iter()
            .zip(crate::discovery::labels())
        {
            if k == "series" && crate::season_packs::enabled() {
                label.push_str(" · 旋风动漫 / Anime Garden")
            }
            if var("VIDEO_INTERNET_ARCHIVE") == "1" {
                label.push_str(" · Internet Archive")
            }
            if !self.preview && var(&format!("{}_LIBRARY", k.to_uppercase())).is_empty() {
                label.push_str(" · 未配置入库目录，仅可订阅")
            }
            out["sources"][k] = json!(label);
        }
        out["kinds"] = json!(["anime", "movie", "series"]);
        out["preview"] = json!(self.preview);
        out["anibt"] = self.personal.lock().unwrap().clone();
        out["downloader"] = downloads::status(self);
        out
    }

    fn project_state(&self, st: &Value, b: &Value) -> Value {
        let compact = b["compact"] == true;
        let mut out = project(st, &["live", "interval", "events"]);
        if !compact {
            for k in [
                "outbox",
                "notes",
                "templates",
                "anibtIgnored",
                "anibtPaused",
            ] {
                if st.get(k).is_some() {
                    out[k] = st[k].clone()
                }
            }
            for k in ["seen", "inventory", "status", "history"] {
                out[k] = json!({})
            }
        }
        let pending = crate::migration::count(st);
        if pending > 0 {
            out["pendingMigration"] = json!(pending);
        }
        out["people"] = Value::Array(
            entries(&st["people"])
                .filter(|(_, r)| r["kind"] != "av")
                .map(|(k, r)| {
                    let mut row = project(
                        r,
                        &[
                            "kind",
                            "role",
                            "ref",
                            "name",
                            "enabled",
                            "at",
                            "added",
                            "error",
                            "creditFilter",
                            "includeFC2",
                        ],
                    );
                    row["key"] = json!(k);
                    row
                })
                .collect(),
        );
        if !self.preview && b["_credits"] == true {
            out["_credits"] = crate::people::pending(st, self.private)
        }
        out["shows"] = json!({});
        out["jobs"] = json!({});
        let jobs = activities(&st["jobs"]);
        let mut items = vec![];
        for (k, v) in entries(&st["shows"]) {
            if v["kind"] == "av" {
                continue;
            }
            out["shows"][k] = v.clone();
            let info = &st["status"][k];
            items.push(summary(k, v, info, &jobs, self.preview));
            if !compact {
                if !info.is_null() {
                    out["status"][k] = info.clone();
                }
                if !st["seen"][k].is_null() {
                    out["seen"][k] = st["seen"][k].clone()
                }
                if v["kind"] == "anime" && !st["history"][k].is_null() {
                    out["history"][k] = st["history"][k].clone();
                    if let Some(history) = out["history"][k].as_object_mut() {
                        for row in history.values_mut() {
                            let mut receipt = Some(row);
                            while let Some(entry) = receipt {
                                remove(entry, "device");
                                receipt = entry.get_mut("previous");
                            }
                        }
                    }
                }
            }
        }
        items.sort_by(|a, b| {
            b["enabled"]
                .as_bool()
                .cmp(&a["enabled"].as_bool())
                .then_with(|| num(&b["updated"]).cmp(&num(&a["updated"])))
                .then_with(|| s(&a["title"]).cmp(s(&b["title"])))
        });
        out["items"] = Value::Array(items);
        if b["_readiness"] == true {
            out["_deliveries"] = json!({})
        }
        for (tag, j) in entries(&st["jobs"]) {
            let key = s(&j["key"]);
            let owner = &st["shows"][key]["kind"];
            let kind = j["kind"].as_str().unwrap_or(s(owner));
            let mut job = project(
                j,
                &[
                    "key",
                    "tag",
                    "at",
                    "progress",
                    "state",
                    "error",
                    "speed",
                    "transferDetail",
                    "previousTransfer",
                ],
            );
            if kind == "av" || owner == "av" {
                continue;
            } else if j["_legacyShow"].is_object() {
                job = project(j, &["key", "tag", "at", "progress", "state", "kind"]);
                job["title"] = st["shows"][key]["title"].clone();
            } else if compact {
                for k in ["title", "path", "n"] {
                    if j.get(k).is_some() && (k != "n" || matches!(kind, "series" | "anime")) {
                        job[k] = j[k].clone()
                    }
                }
            } else {
                job = j.clone();
                if let Some(map) = job.as_object_mut() {
                    map.retain(|k, _| !k.starts_with('_'))
                }
                if matches!(kind, "movie" | "series") {
                    remove(&mut job, "hash");
                    remove(&mut job, "url")
                }
            }
            // Legacy imports may lack the scheduler's transfer identity.
            if !j["_legacyShow"].is_object() && (j["_expected"].is_string() || j["_xl"].is_object())
            {
                job["downloader"] = json!(downloads::engine(j));
            }
            out["jobs"][tag] = job;
            if b["_readiness"] == true
                && let Some(identity) = receipt(st, tag, j)
            {
                out["_deliveries"][tag] = json!(identity);
            }
        }
        if let Some(key) = b["key"].as_str()
            && matches!(
                st["shows"][key]["kind"].as_str(),
                Some("anime" | "series" | "movie")
            )
        {
            out["detail"] = episodes::detail(st, key);
        }
        quality::snapshot(st, &mut out);
        out
    }
}

#[cfg(test)]
#[path = "../tests/unit/snapshot/tests.rs"]
mod tests;
