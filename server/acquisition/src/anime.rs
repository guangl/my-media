//! Subscription policy and the per-controller programme cache live with the host.
use crate::{Acquisition, Result, merge, model, now, num, s};
use mymedia_subscriptions::anime;
use serde_json::{Value, json};

impl Acquisition {
    pub(super) fn weekly(&self) -> Vec<Value> {
        let mut cache = self.calendar.lock().unwrap();
        let time = now();
        if time - cache.0 >= 300 {
            let items = anime::weekly();
            if !items.is_empty() {
                *cache = (time, items);
            }
        }
        if (cache.0 + 28800) / 86400 == (time + 28800) / 86400 {
            cache.1.clone()
        } else {
            vec![]
        }
    }
}

pub fn metadata(show: &mut Value, info: &mut Value) -> Result<Vec<Value>> {
    let id = num(&show["bgm"]);
    if id <= 0 || now() - num(&info["metadata"]) < 43200 {
        return Ok(vec![]);
    }
    let offset = num(&show["feeds"][0]["offset"]);
    if show["automatic"] == true && show["renew"] != true && num(&show["total"]) > 0 {
        return Ok(vec![]);
    }
    let data = anime::episodes(crate::gateways::sources(), id, show["renew"] == true)?;
    if num(&show["total"]) == 0 && offset == 0 && (1..=5000).contains(&data.episode_count) {
        show["total"] = json!(data.episode_count)
    }
    if s(&show["image"]).is_empty() && data.image.starts_with("https://") {
        show["image"] = json!(data.image)
    }
    let mut next = Vec::new();
    for (bgm, image) in data.sequels {
        let mut v = show.clone();
        merge(
            &mut v,
            json!({"season":num(&show["season"])+1,"bgm":bgm,"updated":0,"image":image,"feeds":[{"url":model::feed(bgm),"offset":0}],"start":1,"end":0,"total":0,"day":0,"locked":[],"corrections":{},"skip":[],"renew":false,"upgrade":false}),
        );
        if model::validate(&v).is_ok() {
            next.push(v)
        }
    }
    merge(info, json!({"metadata":now(),"aired":data.aired}));
    Ok(next)
}

#[cfg(test)]
#[path = "../tests/unit/anime/tests.rs"]
mod tests;
