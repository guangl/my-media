//! Subscription policy and the per-controller programme cache live with the host.
use crate::{Acquisition, Result, merge, model, now, num, remove, rows, s};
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

// Keep Bangumi numbers in the cache. Only gaps and inventory use season numbers.
pub(super) fn episode_offset(show: &Value) -> i64 {
    let feeds = rows(&show["feeds"]);
    let url = model::feed(num(&show["bgm"]));
    feeds
        .iter()
        .find(|f| f["url"] == url)
        .or_else(|| feeds.first())
        .map_or(0, |f| num(&f["offset"]))
}

/// The host resolves one Bangumi subject to its position in a TMDB season.
#[derive(Clone, Copy)]
pub struct AnimeGuide {
    pub first: i64,
    pub total: i64,
    pub aired: bool,
    /// Absolute start of a fully aired, declared final block in the local archive.
    /// Zero when the archive cannot independently verify this block.
    pub archive_first: i64,
}

pub fn metadata(
    show: &mut Value,
    info: &mut Value,
    guide: &dyn Fn(&Value) -> Result<Option<AnimeGuide>>,
) -> Result<Vec<Value>> {
    let id = num(&show["bgm"]);
    let interval = if num(&show["total"]) == 0 {
        3600
    } else {
        43200
    };
    if id <= 0 || now() - num(&info["metadata"]) < interval {
        return Ok(vec![]);
    }
    remove(info, "confirmedTotal");
    let offset = episode_offset(show);
    let mapped = guide(show);
    // Reuse the local archive only when both catalogues independently cover
    // the finale. Missing declarations still need a live metadata lookup.
    let data = match mapped {
        Ok(Some(g))
            if g.aired
                && g.archive_first > 0
                && g.archive_first.saturating_add(offset) == g.first
                && (g.first..=5000).contains(&g.total)
                && show["renew"] != true =>
        {
            let count = g.total - g.first + 1;
            let last = g.archive_first + count - 1;
            anime::EpisodeData {
                episode_count: count,
                numbering: Some((g.archive_first, last)),
                aired: (g.archive_first..=last).collect(),
                image: String::new(),
                sequels: vec![],
            }
        }
        _ => anime::episodes(crate::gateways::sources(), id, show["renew"] == true)?,
    };
    let range = data
        .numbering
        .map(|(first, last)| (first.saturating_add(offset), last.saturating_add(offset)));
    // A cour can start after episode one. Only the mapped season can tell
    // whether another cour follows and how many episodes precede this one.
    let season = match mapped {
        Ok(Some(season)) => Some(season),
        Ok(None) if offset == 0 => Some(AnimeGuide {
            first: 1,
            total: data.episode_count,
            aired: true,
            archive_first: 0,
        }),
        _ => None,
    };
    if let Some(AnimeGuide {
        first,
        total,
        aired,
        ..
    }) = season
        && (1..=5000).contains(&total)
        && (1..=total - first + 1).contains(&data.episode_count)
    {
        let current = num(&show["total"]);
        if current == 0 || current == data.episode_count && current < total {
            show["total"] = json!(total);
        }
        if show["total"] == total
            && range == Some((first, total))
            && data.aired.len() as i64 == data.episode_count
            && aired
        {
            info["confirmedTotal"] = json!(total);
        }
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
