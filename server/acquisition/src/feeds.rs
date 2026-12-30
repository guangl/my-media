use crate::discovery::personal;
pub(crate) use crate::discovery::torrent;
use crate::{
    Acquisition, Result, entries,
    model::{self, PERSONAL, matches},
    now, num, remove, rows, s, write_json,
};
use mymedia_subscriptions::feeds::credentials;
#[cfg(test)]
pub(crate) use mymedia_subscriptions::feeds::{episode, mikan, normalize, parse};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs};
pub fn sync(service: &Acquisition, b: &Value) -> Result<()> {
    let _guard = service.subscriptions.lock().unwrap();
    let mut st = service.read();
    let path = service.path.with_extension("anibt");
    if b["disconnect"] == true {
        let mut paused = rows(&st["anibtPaused"]).to_vec();
        for (k, show) in st["shows"].as_object_mut().unwrap() {
            if show["enabled"] == true && rows(&show["feeds"]).iter().any(|f| f["url"] == PERSONAL)
            {
                paused.push(json!(k));
                show["enabled"] = json!(false)
            }
        }
        st["anibtPaused"] = json!(paused);
        service.save_subscriptions(&st)?;
        if path.exists() {
            fs::remove_file(path).map_err(|_| "无法移除个人 RSS")?
        }
        *service.personal.lock().unwrap() = json!({"connected":false});
        return Ok(());
    }
    let params = if let Some(link) = b["link"].as_str() {
        credentials(link)?
    } else {
        serde_json::from_slice(&fs::read(&path).map_err(|_| "请先连接个人 RSS")?)
            .map_err(|_| "个人 RSS 无效")?
    };
    let items = personal(&params)?;
    let mut found = BTreeSet::new();
    let mut skipped = 0;
    let mut added = 0;
    for key in rows(&st["anibtPaused"]).to_vec() {
        if st["shows"][s(&key)].is_object() {
            st["shows"][s(&key)]["enabled"] = json!(true)
        }
    }
    remove(&mut st, "anibtPaused");
    for r in items {
        let bgm = num(&r["bgm"]);
        if !(1..=99999999).contains(&bgm)
            || s(&r["animeTitle"]).is_empty()
            || !matches(
                r"^(?:https://anibt\.net/api/torrent/rel_[a-zA-Z0-9_-]+\.torrent$|magnet:\?xt=urn:bt)",
                s(&r["url"]),
            )
        {
            skipped += 1;
            continue;
        }
        if !found.insert(bgm)
            || rows(&st["anibtIgnored"]).contains(&json!(bgm))
            || entries(&st["shows"]).any(|(_, v)| v["bgm"] == bgm)
        {
            continue;
        }
        if let Ok(mut v) = model::build(
            &json!({"kind":"anime","title":r["animeTitle"],"bgm":bgm}),
            false,
            false,
        ) {
            v["feeds"][0]["url"] = json!(PERSONAL);
            if model::insert(&mut st, "", v).is_ok() {
                added += 1
            }
        }
    }
    if b["link"].is_string() {
        write_json(&path, &params)?
    }
    service.save_subscriptions(&st)?;
    *service.personal.lock().unwrap() =
        json!({"connected":true,"at":now(),"added":added,"matched":found.len(),"skipped":skipped});
    let _ = service.wake.try_send(());
    Ok(())
}
pub fn releases(service: &Acquisition, show: &Value) -> (Vec<Value>, Vec<String>) {
    let personal = rows(&show["feeds"])
        .iter()
        .any(|f| f["url"] == PERSONAL)
        .then(|| {
            fs::read(service.path.with_extension("anibt"))
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        })
        .flatten();
    crate::discovery::feeds(personal, show)
}
#[cfg(test)]
#[path = "../tests/unit/feeds/tests.rs"]
mod tests;
