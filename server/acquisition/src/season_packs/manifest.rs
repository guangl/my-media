//! Match the active transfer and requested episodes against a parsed season.
use crate::{Result, num, s};
#[cfg(test)]
pub(super) use mymedia_subscriptions::season_packs::manifest::parse;
pub(super) use mymedia_subscriptions::season_packs::manifest::{INVALID, safe};
use serde_json::Value;
pub fn verify(show: &Value, job: &Value) -> Result<()> {
    let pack = &job["_pack"];
    let episodes = crate::rows(&job["_episodes"]);
    let all = 1..=num(&show["total"]);
    let subset = job["_wanted"].is_array()
        && job["_xl"].is_null()
        && !episodes.is_empty()
        && episodes.iter().all(|n| all.contains(&num(n)))
        && episodes
            .windows(2)
            .all(|pair| num(&pair[0]) < num(&pair[1]))
        && episodes.contains(&job["n"]);
    if show["kind"] != "series"
        || show["ref"] != pack["ref"]
        || show["season"] != pack["season"]
        || s(&job["hash"]).to_ascii_lowercase() != s(&pack["digest"])
        || !safe(s(&pack["root"]))
        || !(2..=100).contains(&num(&show["total"]))
        || !subset && !episodes.iter().map(num).eq(all)
    {
        return Err(INVALID);
    }
    Ok(())
}
