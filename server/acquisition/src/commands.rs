use crate::{
    Acquisition, Result, catalog, delivery, downloads, entries, feeds,
    model::{self, busy},
    now, num, people, project, quality, remove, rows, s, scheduler, var,
};
use serde_json::{Value, json};

pub fn event(st: &mut Value, key: &str, msg: &str, notify: bool) {
    let show = &st["shows"][key];
    if show["kind"] == "av" {
        return;
    }
    let text = format!("{} · {msg}", show["title"].as_str().unwrap_or("系统"));
    let send = notify && show["notify"] != false;
    if st["events"][0]["text"] == text && now() - num(&st["events"][0]["at"]) < 3600 {
        return;
    }
    let events = st["events"].as_array_mut().unwrap();
    events.truncate(499);
    events.insert(0, json!({"at":now(),"text":text}));
    if send && now() - num(&st["notes"][&text]) > 86400 {
        st["notes"][&text] = json!(now());
        if !var("WEBHOOK").is_empty() {
            st["outbox"].as_array_mut().unwrap().push(json!(text))
        }
    }
}
fn reset(st: &mut Value, key: &str) {
    for j in st["jobs"].as_object_mut().unwrap().values_mut() {
        if key.is_empty() || j["key"] == key {
            if j["_swap"].is_object() {
                j["_swap"]["cancel"] = json!(true)
            }
            for k in ["_watch", "_starting", "_retryAt"] {
                remove(j, k)
            }
        }
    }
}
fn keys(st: &Value, key: &str) -> Result<Vec<String>> {
    if key.is_empty() {
        Ok(entries(&st["shows"]).map(|(k, _)| k.clone()).collect())
    } else if st["shows"][key].is_object() {
        Ok(vec![key.into()])
    } else {
        Err("订阅不存在")
    }
}
impl Acquisition {
    fn delete(&self, st: &mut Value, key: &str) -> Result<()> {
        let show = st["shows"][key].clone();
        if !show.is_object() {
            return Err("订阅不存在");
        }
        if !busy(st, key).is_empty() {
            return Err("仍有未结束的任务");
        }
        if num(&show["bgm"]) > 0 && self.personal.lock().unwrap()["connected"] == true {
            let mut ignored = rows(&st["anibtIgnored"]).to_vec();
            if !ignored.contains(&show["bgm"]) {
                ignored.push(show["bgm"].clone())
            }
            st["anibtIgnored"] = json!(ignored)
        }
        if show["kind"] == "av" || crate::migration::local(&show) {
            remove(&mut st["history"], key);
            st["jobs"]
                .as_object_mut()
                .unwrap()
                .retain(|_, j| j["key"] != key);
        }
        people::remember(st, &show);
        for k in ["shows", "seen", "status", "_metadata"] {
            remove(&mut st[k], key)
        }
        Ok(())
    }

    pub fn command(&self, action: &str, b: &Value) -> Result<Value> {
        if self.preview && !preview_allowed(action) {
            return Err("验收副本禁止调度和下载");
        }
        let key = s(&b["key"]);
        match action {
            "state" => Ok(self.snapshot(b)),
            "organizedPaths" => Ok(self.organized_paths(b)),
            "collection" => self.collection(b),
            "previewDelete" => self.preview_delete(b),
            "seasons" => {
                Ok(json!({"seasons":catalog::seasons(crate::gateways::sources(), s(&b["ref"]))?}))
            }
            "saveSeasons" => self.save_seasons(b),
            "discover" => {
                catalog::discover_with_calendar(crate::gateways::sources(), b, &|| self.weekly())
            }
            "subscribe" => self.subscribe(b),
            "torrent" => feeds::torrent(s(&b["source"]).trim()),
            "preview" => self.preview_show(key, b),
            "people" => people::command(self, b, false),
            "anibt" => {
                feeds::sync(self, b)?;
                Ok(json!({"ok":true}))
            }
            "refresh" => self.refresh(key, b),
            _ => self.change(action, key, b),
        }
    }
    fn subscribe(&self, input: &Value) -> Result<Value> {
        let mut show = catalog::original(crate::gateways::sources(), input)?;
        let seasons = if show["kind"] == "series" && input["season"].is_null() {
            catalog::seasons(crate::gateways::sources(), s(&show["ref"]))?
        } else {
            vec![show["season"].as_i64().unwrap_or(1)]
        };
        if seasons.is_empty() {
            return Err("未找到可订阅的正季");
        }
        let _guard = self.writer.lock().map_err(|_| "订阅写入不可用")?;
        let mut st = self.read();
        let mut keys = Vec::new();
        let mut added = 0;
        for season in seasons {
            show["season"] = json!(season);
            let entry = model::build(&show, false, false)?;
            let existing = entries(&st["shows"])
                .find(|(_, row)| {
                    row["kind"] == entry["kind"]
                        && if row["kind"] == "anime" {
                            row["bgm"] == entry["bgm"]
                        } else {
                            row["ref"] == entry["ref"] && row["season"] == entry["season"]
                        }
                })
                .map(|(k, _)| k.clone());
            let key = if let Some(key) = existing {
                // Recheck local and in-flight episodes before requesting gaps.
                // An explicit pause or ignored episode remains authoritative.
                if st["status"][&key]["finished"] == true {
                    st["shows"][&key]["enabled"] = json!(true);
                    remove(&mut st["status"][&key], "finished");
                }
                if st["shows"][&key]["enabled"] == true {
                    queue_refresh(&mut st, &key)?;
                    remove(&mut st["status"][&key], "backfillPending");
                }
                key
            } else {
                let key = model::insert(&mut st, "", entry)?;
                event(&mut st, &key, "按原名订阅", false);
                added += 1;
                key
            };
            keys.push(key);
        }
        self.commit(&st)?;
        let _ = self.wake.try_send(());
        Ok(json!({"ok":true,"keys":keys,"added":added,"live":st["live"]==true}))
    }

    fn save_seasons(&self, b: &Value) -> Result<Value> {
        if b["show"]["kind"] != "series" {
            return Err("请选择电视剧");
        }
        let numbers = catalog::seasons(crate::gateways::sources(), s(&b["show"]["ref"]))?;
        if numbers.is_empty() || b["seasons"] != json!(numbers) {
            return Err("季数已变化，请重新打开作品资料");
        }
        let _guard = self.writer.lock().unwrap();
        let mut st = self.read();
        let mut added = 0;
        for n in numbers {
            let mut v = b["show"].clone();
            v["season"] = json!(n);
            let show = model::build(&v, false, false)?;
            if entries(&st["shows"])
                .any(|(_, x)| x["kind"] == "series" && x["ref"] == show["ref"] && x["season"] == n)
            {
                continue;
            }
            model::insert(&mut st, "", show)?;
            added += 1;
        }
        if added > 0 {
            event(&mut st, "", &format!("新增 {added} 季订阅"), false);
            self.commit(&st)?;
            let _ = self.wake.try_send(());
        }
        Ok(json!({"ok":true,"added":added}))
    }
    fn preview_show(&self, key: &str, b: &Value) -> Result<Value> {
        let show = model::build(
            &b["show"],
            b["show"]["kind"] == "anime" || b["show"]["kind"].is_null(),
            self.private,
        )?;
        let result = scheduler::review(self, &self.read(), key, &show)?;
        Ok(json!({"rows":result.public,"errors":result.info["errors"],"have":result.info["have"]}))
    }
    fn refresh(&self, key: &str, b: &Value) -> Result<Value> {
        if self.personal.lock().unwrap()["connected"] == true
            && (key.is_empty() || self.read()["shows"][key]["kind"] == "anime")
        {
            feeds::sync(self, &json!({}))?;
        }
        if self.preview {
            return scheduler::preview(self, key);
        }

        self.change("refresh", key, b)
    }
    fn delete_confirmed(&self, st: &mut Value, b: &Value) -> Result<()> {
        let expected = b["expected"]
            .as_object()
            .filter(|v| !v.is_empty())
            .ok_or("请选择订阅")?;
        for (key, identity) in expected {
            let show = &st["shows"][key];
            let current = crate::removal::identity(show);
            if identity != &current {
                return Err("关联订阅已变化");
            }
            self.delete(st, key)?;
            event(st, key, "delete", false);
        }

        Ok(())
    }
    fn load_shows(&self, st: &mut Value, action: &str, b: &Value) -> Result<()> {
        if matches!(action, "preflight" | "cutover")
            && (st["live"] == true
                || ["shows", "jobs", "people"]
                    .iter()
                    .any(|k| entries(&st[*k]).next().is_some()))
        {
            return Err("切换仅适用于空实例");
        }
        if action == "import" && st["live"] == true {
            return Err("先暂停调度");
        }
        if action != "start" {
            for r in b["rows"].as_array().ok_or("订阅备份格式不正确")? {
                let v = model::migrate(r, &b["exclude"], self.private)?;
                if action != "import" && v["kind"] != "anime" {
                    return Err("无效的番剧订阅");
                }
                model::insert(st, "", v).map_err(|_| "存在重复订阅，未导入")?;
            }
            if action != "import" && rows(&b["rows"]).is_empty() {
                return Err("空订阅");
            }
        }

        Ok(())
    }
    fn preflight(&self, st: &Value, b: &Value) -> Result<Value> {
        let mut plan = json!({});
        for (k, v) in entries(&st["shows"]).filter(|(_, v)| v["enabled"] == true) {
            let r = scheduler::review(self, st, k, v)?;
            if !rows(&r.info["errors"]).is_empty() {
                return Err("来源检查失败");
            }
            plan[format!("{} S{}", s(&v["title"]), v["season"])] = json!({"library":rows(&r.info["have"]).len(),"candidates":r.picks.keys().collect::<Vec<_>>()});
        }
        Ok(json!({"count":rows(&b["rows"]).len(),"plan":plan}))
    }
    fn change(&self, action: &str, key: &str, b: &Value) -> Result<Value> {
        let mut key = key.to_owned();
        let _guard = self.writer.lock().map_err(|_| "订阅写入不可用")?;
        let mut st = self.read();
        let mut result = json!({"ok":true});
        let mut log = true;
        let mut msg = action;
        match action {
            "save" => {
                let v = model::build(&b["show"], !key.is_empty(), self.private)?;
                key = model::insert(&mut st, &key, v)?;
                reset(&mut st, &key);
                msg = "保存订阅";
            }
            "delete" => self.delete(&mut st, &key)?,
            "deleteConfirmed" => {
                self.delete_confirmed(&mut st, b)?;
                log = false;
            }
            "toggle" => toggle(&mut st, b)?,
            "interval" if b.get("avSource").is_some() => return Err("请使用电影来源设置"),
            "interval" => {
                st["interval"] = json!(
                    b["minutes"]
                        .as_i64()
                        .ok_or("请输入检查间隔")?
                        .clamp(1, 1440)
                )
            }
            "template" => {
                let v = model::build(&b["show"], true, self.private)?;
                if v["kind"] != "anime" {
                    return Err("无效模板");
                }
                st["templates"][b["name"].as_str().ok_or("请指定模板名")?] =
                    project(&v, model::RULES);
            }
            "import" | "preflight" | "cutover" | "start" => {
                self.load_shows(&mut st, action, b)?;
                if action == "import" {
                    msg = "导入订阅"
                } else {
                    downloads::guard_start(&st)?;
                    if action == "preflight" {
                        return self.preflight(&st, b);
                    }
                    if b["stopped"] != true {
                        return Err("请先停用原调度器");
                    }
                    if action == "cutover" {
                        st["interval"] = json!(
                            b["interval"]
                                .as_i64()
                                .ok_or("请输入检查间隔")?
                                .clamp(1, 1440)
                        )
                    } else {
                        msg = "开始调度"
                    }
                    st["live"] = json!(true);
                }
            }
            "pause" => {
                st["live"] = json!(false);
                reset(&mut st, "");
                msg = "暂停调度"
            }
            "refresh" => queue_refresh(&mut st, &key)?,
            "backfill" => {
                result["count"] = json!(backfill(&mut st, &key, b)?);
                log = false;
            }
            "rollback" => {
                delivery::rollback(&mut st, &key, num(&b["n"]))?;
                msg = "已回滚并锁定版本"
            }
            "switchSource" => {
                crate::recovery::request(&mut st, s(&b["tag"]))?;
                log = false
            }
            "stop" | "startTask" | "deleteTask" | "retry" => {
                downloads::control(&mut st, action, s(&b["tag"]))?;
                log = false
            }
            "credit" => {
                people::resolve(&mut st, b, self.private)?;
                log = false
            }
            "quality" if crate::migration::legacy(&b["_movie"]) => return Err("旧任务待迁移"),
            "quality" => {
                result = quality::command(self, &mut st, b)?;
                log = false
            }
            _ => return Err("未知操作"),
        }
        if log {
            event(&mut st, &key, msg, false)
        }
        if st != self.read() {
            self.commit(&st)?;
            let _ = self.wake.try_send(());
        }
        Ok(result)
    }
}

fn preview_allowed(action: &str) -> bool {
    matches!(
        action,
        "state"
            | "collection"
            | "save"
            | "seasons"
            | "saveSeasons"
            | "import"
            | "delete"
            | "previewDelete"
            | "deleteConfirmed"
            | "toggle"
            | "preview"
            | "template"
            | "discover"
            | "people"
            | "anibt"
            | "torrent"
            | "interval"
            | "refresh"
    )
}

fn toggle(st: &mut Value, b: &Value) -> Result<()> {
    let enabled = b["enabled"].as_bool().ok_or("请指定是否启用订阅")?;
    for k in b["keys"].as_array().ok_or("订阅不存在")? {
        let k = s(k);
        if st["shows"][k].is_null() {
            return Err("订阅不存在");
        }
        if crate::migration::local(&st["shows"][k]) {
            if enabled {
                return Err("已入库的私密影片不能通过普通电影来源重新订阅");
            }
            continue;
        }
        st["shows"][k]["enabled"] = json!(enabled);
        reset(st, k);
        if !st["status"][k].is_null() {
            for field in ["backfillPending", "finished", "localCheck"] {
                remove(&mut st["status"][k], field)
            }
        }
    }

    Ok(())
}
fn queue_refresh(st: &mut Value, key: &str) -> Result<()> {
    if key.is_empty() {
        for rule in st["people"].as_object_mut().unwrap().values_mut() {
            if rule["enabled"] == true {
                rule["at"] = json!(0)
            }
        }
    }
    for k in keys(st, key)? {
        let info = &mut st["status"][&k];
        info["at"] = json!(0);
        remove(info, "localCheck");
        remove(info, "metadata")
    }

    Ok(())
}
fn backfill(st: &mut Value, key: &str, b: &Value) -> Result<usize> {
    if st["live"] != true {
        return Err("请先恢复自动调度");
    }
    if key.is_empty() && b["all"] != true {
        return Err("请选择待补齐的订阅");
    }
    let mut count = 0;
    for k in keys(st, key)? {
        if st["shows"][&k]["enabled"] == true
            && matches!(s(&st["shows"][&k]["kind"]), "anime" | "series")
            && st["status"][&k]["finished"] != true
            && rows(&st["status"][&k]["errors"]).is_empty()
            && busy(st, &k).is_empty()
            && rows(&st["status"][&k]["gaps"])
                .iter()
                .any(|n| !rows(&st["shows"][&k]["skip"]).contains(n))
        {
            st["status"][&k]["backfillPending"] = json!(true);
            count += 1;
        }
    }
    if count == 0 {
        return Err("当前没有可补齐的订阅");
    }

    Ok(count)
}

#[cfg(test)]
#[path = "../tests/unit/commands/tests.rs"]
mod tests;
