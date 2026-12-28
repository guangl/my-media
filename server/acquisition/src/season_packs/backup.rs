//! The host selects missing episodes and excludes all owned transfers.
use crate::{Result, entries, num, releases, rows, s, var};
use mymedia_subscriptions::season_packs::backup;
#[cfg(test)]
use mymedia_subscriptions::season_packs::backup::candidates;
use serde_json::{Value, json};
pub fn replacement(show: &Value, st: &Value, key: &str, tasks: &[Value]) -> Result<Option<Value>> {
    let Some(id) = s(&show["ref"])
        .strip_prefix("tvmaze:")
        .and_then(|x| x.parse::<i64>().ok())
    else {
        return Ok(None);
    };
    if !super::enabled()
        || !var("MYMEDIA_METADATA_URL").is_empty()
        || !rows(&show["skip"]).is_empty()
        || !rows(&st["status"][key]["aired"])
            .iter()
            .map(num)
            .eq(1..=num(&show["total"]))
    {
        return Ok(None);
    }
    let missing: Vec<_> = (1..=num(&show["total"]))
        .filter(|n| st["history"][key][n.to_string()].is_null())
        .collect();
    let Some(&first) = missing.first() else {
        return Ok(None);
    };
    let excluded = rows(&show["_exclude"])
        .iter()
        .map(s)
        .chain(tasks.iter().map(|t| s(&t["hash"])))
        .chain(entries(&st["jobs"]).map(|(_, j)| s(&j["_expected"])))
        .map(str::to_ascii_lowercase)
        .collect();
    let Some((url, pack)) = backup::search(show, id, excluded)? else {
        return Ok(None);
    };
    let mut row = json!({"n":first,"url":url,"score":releases::rank(s(&pack["root"])),"_pack":pack,"_episodes":missing});
    let count = missing.len();
    let label = if count == 1 {
        format!("第 {first} 集")
    } else if count as i64 == num(&show["total"]) {
        format!("全 {count} 集")
    } else {
        format!("补 {count} 集")
    };
    row["title"] = json!(format!(
        "{} · 第 {} 季{label} · Knaben",
        s(&show["title"]),
        show["season"]
    ));
    let groups = super::groups(show, &pack)?;
    let size: i64 = missing
        .iter()
        .flat_map(|n| &groups[n])
        .map(|name| num(&pack["sizes"][name]))
        .sum();
    row["size"] = json!(size);
    if count as i64 != num(&show["total"]) {
        row["_selectFeature"] = crate::project(show, &["kind", "season", "total", "title", "ref"]);
    }
    Ok(Some(row))
}
#[cfg(test)]
#[path = "../../tests/unit/season_packs/backup/tests.rs"]
mod tests;
