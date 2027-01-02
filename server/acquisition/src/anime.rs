//! Subscription policy and the per-controller programme cache live with the host.
use crate::{Acquisition, Result, merge, model, now, num, releases, remove, rows, s};
use mymedia_subscriptions::{anime, model::single_special};
use serde_json::{Value, json};

impl Acquisition {
    pub(super) fn weekly(&self) -> Vec<Value> {
        let mut cache = self.calendar.lock().unwrap();
        let time = now();
        if time - cache.0 >= 300 {
            let items = crate::discovery::weekly();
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
    if single_special(show) {
        return num(&show["start"]) - 1;
    }
    let feeds = rows(&show["feeds"]);
    let url = model::feed(num(&show["bgm"]));
    feeds
        .iter()
        .find(|f| f["url"] == url)
        .or_else(|| feeds.first())
        .map_or(0, |f| num(&f["offset"]))
}

// An automatic subject feed may carry absolute, season or cour numbers.
// Keep custom feeds and explicit corrections literal. Never guess when the
// same bare number can identify two different episodes of a split season.
pub(super) fn release_number(show: &Value, row: &Value) -> i64 {
    if single_special(show) {
        let target = num(&show["start"]);
        return if row["index"] == 0
            && row["ep"] == 1
            && row["episodeRange"].is_null()
            && releases::episode(s(&row["title"])).is_none_or(|pair| pair == (0, target))
        {
            target
        } else {
            0
        };
    }
    if let Some(n) = show["corrections"][s(&row["title"])].as_i64() {
        return n;
    }
    let ep = num(&row["ep"]);
    if ep <= 0 {
        return 0;
    }
    let feed = &show["feeds"][num(&row["index"]) as usize];
    let offset = num(&feed["offset"]);
    let shifted = ep.saturating_add(offset);
    let first = num(&show["start"]);
    let total = num(&show["total"]);
    if show["automatic"] != true
        || offset >= 0
        || !(2..=total).contains(&first)
        || feed["url"] != model::feed(num(&show["bgm"]))
    {
        return shifted;
    }
    let season = first..=total;
    if let Some((sn, n)) = releases::episode(s(&row["title"])) {
        return if sn == num(&show["season"])
            && season.contains(&n)
            && (n == ep || n == shifted || n - first + 1 == ep)
        {
            n
        } else {
            0
        };
    }
    let relative = ep.saturating_add(first - 1);
    let mut options = [shifted, ep, relative]
        .into_iter()
        .filter(|n| season.contains(n));
    match (options.next(), options.next()) {
        (Some(n), None) => n,
        _ => 0,
    }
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
    if single_special(show) {
        // Recheck the subject target even when the previous air date is cached.
        let mapped = guide(show)?.ok_or("缺少番剧特别篇映射")?;
        if mapped.first != num(&show["start"])
            || mapped.first != mapped.total
            || mapped.archive_first != 1
        {
            return Err("番剧特别篇映射冲突");
        }
        if !mapped.aired {
            return Err("特别篇尚未确认播出");
        }
        merge(
            info,
            json!({"metadata":now(),"aired":[1],"confirmedTotal":1}),
        );
        return Ok(vec![]);
    }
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
        _ => crate::discovery::episodes(id, show["renew"] == true)?,
    };
    // The default automatic RSS feed already converts whole seasons to
    // 1..N. Apply the same conversion to the calendar only when a complete
    // contiguous block agrees with the configured season length.
    let mut data = data;
    if show["automatic"] == true
        && offset == 0
        && num(&show["start"]) == 1
        && num(&show["season"]) > 1
        && rows(&show["feeds"]).len() == 1
        && show["feeds"][0]["url"] == model::feed(id)
        && let Some((first, last)) = data.numbering
        && first > 1
        && last - first + 1 == num(&show["total"])
        && matches!(mapped, Ok(None) | Ok(Some(AnimeGuide { first: 1, .. })))
    {
        for ep in &mut data.aired {
            *ep -= first - 1;
        }
        data.numbering = Some((1, data.episode_count));
    }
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
