//! Read and add collection members against one consistent subscription state.
use crate::{Acquisition, Result, commands::event, entries, model, s, snapshot};
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn existing(state: &Value, preview: bool, movies: &Value) -> Value {
    let jobs = snapshot::activities(&state["jobs"]);
    let mut states = json!({});
    for (id, show) in entries(&state["shows"]) {
        let key = s(&show["ref"]);
        if show["kind"] != "movie" || movies.get(key).is_none() {
            continue;
        }
        let item = snapshot::summary(id, show, &state["status"][id], &jobs, preview);
        states[key] = json!(match s(&item["status"]) {
            "下载中" => "下载中",
            "异常" => "订阅异常",
            "已完成" => "已交付，待匹配",
            "已暂停" => "已暂停",
            _ => "已订阅",
        });
    }
    states
}

impl Acquisition {
    pub(crate) fn collection(&self, body: &Value) -> Result<Value> {
        let movies = &body["movies"];
        let selected: BTreeSet<String> =
            serde_json::from_value(body["keys"].clone()).map_err(|_| "请选择合集成员")?;
        if !movies.is_object() {
            return Err("合集成员无效");
        }
        if !selected.is_empty() && self.writer.is_poisoned() {
            return Err("订阅写入不可用");
        }
        let _guard = (!selected.is_empty())
            .then(|| self.subscriptions.lock())
            .transpose()
            .map_err(|_| "订阅写入不可用")?;
        let mut st = self.read();
        let mut states = existing(&st, self.preview, movies);
        let mut added = 0;
        let mut failed = Vec::new();
        for (key, film) in entries(movies) {
            if !states[key].is_null() {
                continue;
            }
            states[key] = json!("缺失");
            if !selected.contains(key) {
                continue;
            }
            let image = s(&film["poster"]).replace("/t/p/w500/", "/t/p/w342/");
            let show = json!({"kind":"movie","ref":key,"title":s(&film["title"]),"year":film["year"],
                "image":image,"originalTitle":s(&film["originalTitle"])});
            if key.starts_with("tmdb:")
                && let Ok(id) = model::build(&show, false, self.private)
                    .and_then(|show| model::insert(&mut st, "", show))
            {
                states[key] = json!("已订阅");
                event(&mut st, &id, "保存订阅", false);
                added += 1;
            } else {
                failed.push(key);
            }
        }
        if added > 0 {
            self.save_subscriptions(&st)?;
            let _ = self.wake.try_send(());
        }
        Ok(
            json!({"states":states,"added":added,"failed":failed,"preview":self.preview,"live":st["live"]}),
        )
    }
}

#[cfg(test)]
#[path = "../tests/unit/collection/tests.rs"]
mod tests;
