use crate::project;
use crate::{Result, entries, id, merge, num, remove, rows, s};
use mymedia_subscriptions::model as subscription;
#[cfg(test)]
pub(crate) use mymedia_subscriptions::model::code;
pub(crate) use mymedia_subscriptions::model::{
    PERSONAL, RULES, date, feed, matches, normalize_feeds, upcoming,
};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

pub fn name(show: &Value) -> String {
    media_organizer_core::intake::title(s(&show["kind"]), s(&show["title"]))
        .unwrap_or_default()
        .to_owned()
}

// Directory component limits apply after the organizer strips legacy
// year and provider suffixes. Keep display titles intact for the catalogue.
fn check_destination(show: &Value) -> Result<()> {
    if name(show).is_empty() {
        return Err("无效的订阅");
    }
    Ok(())
}

pub fn build(row: &Value, backup: bool, private: bool) -> Result<Value> {
    let mut show = subscription::build(row, backup, private)?;
    // The organizer already creates a season directory. Preserve title
    // qualifiers, explicit edits and imported names.
    if !backup && show["kind"] == "anime" && num(&show["season"]) > 1 {
        static SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)^(\S.*?)\s*(?:第\s*(?:[一二三四五六七八九十]|[0-9]{1,2})\s*季|\s+Season\s+[0-9]{1,2})$").unwrap()
        });
        if let Some(parts) = SUFFIX.captures(s(&show["title"])) {
            show["title"] = json!(parts[1].trim_end());
        }
    }
    check_destination(&show)?;
    Ok(show)
}

pub fn validate(show: &Value) -> Result<()> {
    subscription::validate(show)?;
    check_destination(show)
}

pub fn active(j: &Value) -> bool {
    !matches!(s(&j["state"]), "取消" | "完成")
}
pub fn busy(st: &Value, key: &str) -> Vec<i64> {
    entries(&st["jobs"])
        .filter(|(_, j)| j["key"] == key && active(j))
        .flat_map(|(_, j)| {
            if j["_pack"].is_object() {
                rows(&j["_episodes"]).iter().map(num).collect::<Vec<_>>()
            } else {
                vec![num(&j["n"])]
            }
        })
        .collect()
}
pub fn insert(st: &mut Value, key: &str, v: Value) -> Result<String> {
    let old = &st["shows"][key];
    if !key.is_empty() {
        if old.is_null() {
            return Err("订阅不存在");
        }
        if v["kind"] != "anime" || old["kind"] != "anime" {
            return Err("请通过暂停或取消管理影视订阅");
        }
        if ["title", "season", "bgm"].iter().any(|k| old[*k] != v[*k])
            && (!busy(st, key).is_empty() || !st["history"][key].is_null())
        {
            return Err("已有任务，请新建订阅");
        }
    }
    for (k, x) in entries(&st["shows"]) {
        if k == key || x["kind"] != v["kind"] {
            continue;
        }
        if v["kind"] == "anime" && key.is_empty() && num(&v["bgm"]) > 0 && x["bgm"] == v["bgm"] {
            return Err("该作品已订阅");
        }
        if x["season"] == v["season"]
            && ((name(x).to_lowercase() == name(&v).to_lowercase()
                && (v["kind"] == "anime" || num(&x["year"]) == num(&v["year"])))
                || v["kind"] != "anime" && x["ref"] == v["ref"])
        {
            return Err("订阅已存在");
        }
    }
    let key = if key.is_empty() {
        id()
    } else {
        key.to_string()
    };
    if old["title"] == v["title"] && old["season"] == v["season"] {
        for field in [
            "metadata",
            "confirmedTotal",
            "displayTotal",
            "aired",
            "warnings",
        ] {
            remove(&mut st["status"][&key], field);
        }
        merge(
            &mut st["status"][&key],
            json!({"at":0,"decisions":[],"errors":[],"finished":false}),
        );
    } else {
        remove(&mut st["status"], &key)
    }
    remove(&mut st["seen"], &key);
    st["shows"][&key] = v;
    Ok(key)
}

#[cfg(test)]
#[path = "../tests/unit/model/tests.rs"]
mod tests;
pub fn migrate(row: &Value, exclude: &Value, private: bool) -> Result<Value> {
    if row.get("feeds").is_some() || matches!(s(&row["kind"]), "movie" | "series" | "av") {
        return build(row, true, private);
    }
    let mut v = project(row, &["title", "season", "image", "exclude"]);
    let mut feeds = vec![project(row, &["url", "offset"])];
    feeds.extend_from_slice(rows(&row["standbyRssList"]));
    let bgm = Regex::new(r"/subject/(\d+)")
        .unwrap()
        .captures(s(&row["bgmUrl"]))
        .and_then(|c| c[1].parse::<i64>().ok())
        .unwrap_or_default();
    let day = "一二三四五六日"
        .chars()
        .position(|d| s(&row["weekLabel"]) == format!("星期{d}"))
        .map_or(0, |n| n + 1);
    merge(
        &mut v,
        json!({"feeds":feeds,"bgm":bgm,"enabled":row["enable"],"day":day,"updated":num(&row["lastDownloadTime"]) as f64/1000.0,"total":num(&row["totalEpisodeNumber"]),"notify":row["message"]!=false,"skip":rows(&row["notDownload"]),"include":rows(&row["match"]),"start":if row["downloadNew"]==true{num(&row["currentEpisodeNumber"]).saturating_add(1)}else{1}}),
    );
    let mut excluded = rows(&v["exclude"]).to_vec();
    remove(&mut v, "exclude");
    let mut show = build(&v, true, private)?;
    if row["globalExclude"] == true {
        for x in rows(if exclude.is_null() {
            &show["exclude"]
        } else {
            exclude
        }) {
            if !excluded.contains(x) {
                excluded.push(x.clone())
            }
        }
    }
    show["exclude"] = json!(excluded);
    validate(&show)?;
    Ok(show)
}
