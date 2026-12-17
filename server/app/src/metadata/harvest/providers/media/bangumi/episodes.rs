// Adapted for MyMedia from guangl/collect-metadata 4552833 (Apache-2.0).
use super::text;
use serde_json::{Value, json};
fn episode_number(episode: &Value, special: bool) -> Value {
    let number = if special {
        &episode["sort"]
    } else {
        episode
            .get("ep")
            .filter(|ep| ep.as_f64().is_some_and(|ep| ep > 0.0))
            .unwrap_or(&episode["sort"])
    };
    let number = number.as_f64().filter(|&number| number > 0.0);
    match number {
        Some(number) if number.fract() == 0.0 && number <= f64::from(u32::MAX) => {
            json!(number as u32)
        }
        _ => json!(number),
    }
}

pub(super) fn episode_fields(episode: &Value) -> Option<Value> {
    let id = episode["id"].as_u64()?;
    let special = match episode["type"].as_u64()? {
        0 => false,
        1 => true,
        _ => return None,
    };
    let title_cn = text(&episode["name_cn"]);
    let title = title_cn
        .or_else(|| text(&episode["name"]))
        .unwrap_or(if special {
            "特别篇"
        } else {
            "未命名分集"
        });
    let number = episode_number(episode, special);
    Some(json!({
        "id": id,
        "season": special.then_some(0),
        "number": number,
        "title": title,
        "title_cn": title_cn,
        "title_original": text(&episode["name"]),
        "description": text(&episode["desc"]),
        "date": text(&episode["airdate"]),
        "runtime_minutes": episode_minutes(episode),
        "url": format!("https://bgm.tv/ep/{id}"),
    }))
}

pub(super) fn episode_minutes(episode: &Value) -> Option<u64> {
    let seconds = episode["duration_seconds"].as_u64()?.checked_add(30)?;
    let minutes = seconds / 60;
    (minutes > 0).then_some(minutes)
}
