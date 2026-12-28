use crate::{Acquisition, Result, entries, id, merge, model, now, num, remove, rows, s};
#[cfg(test)]
use mymedia_subscriptions::people::{PRIVATE_ERROR, private_works, profile_name};
use mymedia_subscriptions::people::{credits, marker, name, search};
use serde_json::{Value, json};
use std::collections::BTreeSet;
fn seen(rule: &mut Value, m: &str) {
    if !rows(&rule["seen"]).contains(&json!(m)) {
        rule["seen"].as_array_mut().unwrap().push(json!(m))
    }
}
pub fn remember(st: &mut Value, v: &Value) {
    let m = marker(v);
    for r in st["people"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .filter(|r| r["kind"] == v["kind"])
    {
        seen(r, &m);
        remove(&mut r["_pending"], &m)
    }
}
fn append(st: &mut Value, r: &mut Value, v: Value) {
    let m = marker(&v);
    if rows(&r["seen"]).contains(&json!(m)) {
        return;
    }
    if model::insert(st, "", v).is_ok() {
        r["added"] = json!(num(&r["added"]) + 1)
    }
    seen(r, &m)
}
fn collect_works(
    data: Vec<Value>,
    rule: &Value,
    op: &str,
    private: bool,
) -> (Vec<Value>, BTreeSet<String>) {
    let mut unique = BTreeSet::new();
    let mut works = vec![];
    let kind = s(&rule["kind"]);
    for v in data {
        if v["kind"] == kind
            && let Ok(mut show) = model::build(&v, false, private)
            && unique.insert(marker(&show))
        {
            if op == "works" && show["releaseDate"].is_string() {
                show["upcoming"] = json!(model::upcoming(&show["releaseDate"]))
            }
            if rule["includeFC2"] == true || !s(&show["ref"]).starts_with("av:FC2-") {
                works.push(show)
            }
        }
    }
    (works, unique)
}

pub fn command(service: &Acquisition, b: &Value, automatic: bool) -> Result<Value> {
    let op = s(&b["op"]);
    let key = s(&b["key"]);
    let st = service.read();
    let manage = matches!(op, "toggle" | "refresh" | "unfollow");
    let rule = if manage { &st["people"][key] } else { b };
    let kind = s(&rule["kind"]);
    let role = s(&rule["role"]);
    if manage && (!rule.is_object() || kind == "av" && !service.private) {
        return Err("人物订阅不存在");
    }
    if !matches!(
        (kind, role),
        ("movie", "director" | "actor") | ("series", "actor") | ("av", "actress")
    ) {
        return Err("请选择对应的媒体类型和人物身份");
    }
    if kind == "av" && !service.private {
        return Err("旧订阅已保留待迁移，请按电影名称重新搜索");
    }
    if op == "search" {
        return search(crate::gateways::sources(), kind, &name(&b["q"])?);
    }
    if op == "refresh" && rule["enabled"] != true {
        return Err("人物订阅不存在或已暂停");
    }
    let mut error = "";
    let mut works = vec![];
    let mut unique = BTreeSet::new();
    let mut aliases = if manage {
        rule["_profile"].clone()
    } else {
        Value::Null
    };
    if matches!(op, "works" | "follow" | "refresh") {
        match credits(
            crate::gateways::sources(),
            rule,
            op == "refresh",
            &mut aliases,
        ) {
            Ok(data) => {
                (works, unique) = collect_works(data, rule, op, service.private);
            }
            Err(e) if op == "refresh" => {
                error = if kind == "av" {
                    "私密人物来源暂不可用或需验证"
                } else {
                    e
                }
            }
            Err(e) => return Err(e),
        }
        if op == "works" {
            return Ok(json!(works));
        }
        if unique.is_empty() && error.is_empty() {
            error = "暂无可确认的相关作品"
        }
    }
    let _guard = service.writer.lock().unwrap();
    let mut next = service.read();
    let ok = json!({"ok":true});
    if manage && next["people"][key] != *rule || automatic && next["live"] != true {
        return Ok(ok);
    }
    match op {
        "follow" => {
            if !error.is_empty() {
                return Err(error);
            }
            if entries(&next["people"])
                .any(|(_, x)| x["kind"] == kind && x["role"] == role && x["ref"] == b["ref"])
            {
                return Err("已订阅该人物的这类作品");
            }
            let mut r = json!({"kind":kind,"role":role,"ref":b["ref"],"name":name(&b["name"])?,"seen":unique,"at":now(),"enabled":true,"added":0,"error":""});
            if kind == "av" {
                r["_fullCredits"] = json!(true);
                if !aliases.is_null() {
                    r["_profile"] = aliases;
                }
                r["includeFC2"] = json!(b["includeFC2"] == true);
                if !b["creditFilter"].is_null() {
                    if !matches!(s(&b["creditFilter"]), "all" | "solo") {
                        return Err("无效的作品筛选");
                    }
                    r["creditFilter"] = b["creditFilter"].clone()
                }
            }
            next["people"][id()] = r
        }
        "toggle" => {
            next["people"][key]["enabled"] =
                json!(b["enabled"].as_bool().ok_or("请指定是否启用人物订阅")?);
            remove(&mut next["people"][key], "_pending");
        }
        "unfollow" => remove(&mut next["people"], key),
        "refresh" => {
            let mut r = rule.clone();
            if error.is_empty() && !aliases.is_null() {
                r["_profile"] = aliases;
            }
            if kind == "av" && r["_fullCredits"] != true && !works.is_empty() {
                let mut baseline = false;
                for v in &works {
                    let m = marker(v);
                    baseline |= rows(&r["seen"]).contains(&json!(m));
                    if baseline {
                        seen(&mut r, &m)
                    }
                }
                if !baseline {
                    for m in &unique {
                        seen(&mut r, m)
                    }
                }
                r["_fullCredits"] = json!(true)
            }
            // A failed lookup cannot establish that pending credits disappeared.
            if error.is_empty()
                && let Some(p) = r["_pending"].as_object_mut()
            {
                p.retain(|k, _| unique.contains(k))
            }
            for v in works {
                let m = marker(&v);
                if rows(&r["seen"]).contains(&json!(m)) {
                    continue;
                }
                if kind == "av" && r["creditFilter"].is_string() && !service.preview {
                    if r["_pending"][&m].is_null() {
                        r["_pending"][&m] = v
                    }
                } else {
                    append(&mut next, &mut r, v)
                }
            }
            merge(&mut r, json!({"at":now(),"error":error}));
            next["people"][key] = r
        }
        _ => return Err("未知的人物订阅操作"),
    }
    service.commit(&next)?;
    if !automatic {
        let _ = service.wake.try_send(());
    }
    Ok(ok)
}
pub fn pending(st: &Value, private: bool) -> Value {
    if !private || st["live"] != true {
        return json!([]);
    }
    Value::Array(
        entries(&st["people"])
            .filter(|(_, r)| r["enabled"] == true && r["kind"] == "av")
            .flat_map(|(k, r)| {
                entries(&r["_pending"])
                    .filter(|(key, v)| {
                        num(&v["_due"]) <= now() && !rows(&r["seen"]).contains(&json!(key))
                    })
                    .map(move |(_, v)| json!({"rule":k,"kind":"av","ref":v["ref"]}))
            })
            .take(2)
            .collect(),
    )
}
pub fn resolve(st: &mut Value, b: &Value, private: bool) -> Result<()> {
    if !private || st["live"] != true {
        return Ok(());
    }
    if b["rule"].is_null() {
        let k = s(&b["key"]);
        let v = &st["shows"][k];
        if v["kind"] == "av"
            && v["enabled"] == true
            && v["ref"] == b["ref"]
            && model::upcoming(&b["date"])
            && model::date(&v["releaseDate"]) < model::date(&b["date"])
            && model::busy(st, k).is_empty()
        {
            st["shows"][k]["releaseDate"] = b["date"].clone();
            merge(&mut st["status"][k], json!({"at":0,"errors":[]}))
        }
        return Ok(());
    }
    let k = s(&b["rule"]);
    let mut r = st["people"][k].clone();
    let m = marker(b);
    let mut v = r["_pending"][&m].clone();
    if r["enabled"] != true || v.is_null() || v["ref"] != b["ref"] {
        return Ok(());
    }
    if r["creditFilter"] == "solo" && b["solo"] == false {
        seen(&mut r, &m)
    } else if model::date(&b["date"])
        .or(model::date(&v["releaseDate"]))
        .is_none()
        || r["creditFilter"] == "solo" && b["solo"] != true
    {
        st["people"][k]["_pending"][&m]["_due"] = json!(now() + 900);
        return Ok(());
    } else {
        remove(&mut v, "_due");
        if model::date(&b["date"]) > model::date(&v["releaseDate"]) {
            v["releaseDate"] = b["date"].clone()
        }
        append(st, &mut r, v)
    }
    remove(&mut r["_pending"], &m);
    st["people"][k] = r;
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/people/tests.rs"]
mod tests;
