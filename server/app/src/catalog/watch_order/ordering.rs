use serde_json::{Value, json};

fn relation(row: &Value, season: Option<i64>) -> &'static str {
    let tags = ["title", "label", "filename"]
        .map(|key| row[key].as_str().unwrap_or_default())
        .join(" ")
        .to_uppercase();
    let has = |words: &[&str]| words.iter().any(|word| tags.contains(word));
    if has(&["总集篇", "總集篇", "RECAP"]) {
        return "recap";
    }
    match row["linked_relation"].as_str() {
        Some("前传") => "prequel",
        Some("续作") => "sequel",
        Some("外传") => "side_story",
        Some("剧场版") => "movie",
        Some("OVA") => "ova",
        Some("OAD") => "oad",
        Some("特别篇" | "特別篇") => "special",
        _ if row["kind"] == "movie" || has(&["剧场版", "劇場版"]) => "movie",
        _ if has(&["前传", "前傳"]) => "prequel",
        _ if has(&["续作", "續作"]) => "sequel",
        _ if has(&["外传", "外傳"]) => "side_story",
        _ if has(&["OVA"]) => "ova",
        _ if has(&["OAD"]) => "oad",
        _ if season == Some(0) || has(&["特别篇", "特別篇"]) => "special",
        _ if row["primary_work"] == true => "main",
        _ => "related",
    }
}

// Rank the same snapshot twice without changing the original response order.
pub(super) fn annotate(rows: &mut [Value]) {
    let mut indices: Vec<_> = (0..rows.len()).collect();
    let mut keys = Vec::with_capacity(rows.len());
    for row in rows.iter_mut() {
        let number = |key: &str| row[key].as_str()?.parse::<i64>().ok();
        let season = number("season");
        let episode = number("episode").unwrap_or_default();
        let code = relation(row, season);
        let special = season == Some(0) || matches!(code, "special" | "ova" | "oad");
        let priority = match code {
            "prequel" => 0,
            "main" => 1,
            "sequel" => 3,
            _ => 2,
        };
        row["plan"] = json!({"relation":code, "special":special});
        keys.push((priority, season.unwrap_or_default(), episode));
    }
    indices.sort_unstable_by_key(|&i| {
        (
            keys[i],
            rows[i]["air"].as_str().unwrap_or("9999"),
            rows[i]["id"].as_str(),
        )
    });
    for (rank, &i) in indices.iter().enumerate() {
        rows[i]["plan"]["story_rank"] = rank.into();
    }
    // Stable sort preserves story order for equal or missing air dates.
    indices.sort_by_key(|&i| rows[i]["air"].as_str().unwrap_or("9999"));
    for (rank, i) in indices.into_iter().enumerate() {
        rows[i]["plan"]["air_rank"] = rank.into();
    }
}
