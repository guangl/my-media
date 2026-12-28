use super::super::{chinese_field, chinese_text, localized_field, string, tagged_chinese};
use crate::catalog;
use chrono::NaiveDate;
use serde_json::{Value, json};

pub(super) fn episode_interval(fields: &Value, custom: i32, fallback: i32) -> i32 {
    if ["episodeTitle", "episodeSummary", "still"]
        .iter()
        .any(|key| string(&fields[key]).is_empty())
    {
        fallback
    } else if custom > 0 {
        custom
    } else if fields["_episodeFallback"] == "ja" {
        fallback.min(7)
    } else {
        365
    }
}

pub(super) fn refresh_days(fields: &Value, custom: i32, today: NaiveDate) -> i32 {
    if custom > 0 {
        return custom;
    }
    if string(&fields["title"]).is_empty() || string(&fields["summary"]).is_empty() {
        return 1;
    }
    let status = fields
        .get("_machineSource")
        .and_then(|v| v.get("status"))
        .unwrap_or(&fields["status"]);
    let date = match string(status).to_lowercase().as_str() {
        "ended" | "canceled" | "完结" | "已完结" | "finished" => string(&fields["ended"]),
        "released" => string(&fields["date"]),
        _ => return 1,
    };
    match NaiveDate::parse_from_str(&date, "%Y-%m-%d") {
        Ok(d) if (today - d).num_days() >= 30 => 30,
        Ok(d) if d <= today => 7,
        _ => 1,
    }
}

pub(super) fn ordinal(text: &str) -> bool {
    text.strip_prefix('第')
        .and_then(|s| s.strip_suffix(['話', '话', '集', '回']))
        .is_some_and(|n| n.trim().parse::<u32>().is_ok())
}

pub(super) fn core_text(key: &str) -> bool {
    matches!(
        key,
        "title" | "summary" | "seasonTitle" | "episodeTitle" | "episodeSummary"
    )
}

pub(crate) fn plausible_translation(language: &str, text: &str) -> bool {
    if text.trim().is_empty() || text.contains(['<', '>', '\0']) || text.contains("://") {
        return false;
    }
    match language.split('-').next() {
        Some("zh") => tagged_chinese(text),
        Some("ja") => text
            .chars()
            .any(|c| matches!(c,'㐀'..='鿿'|'ぁ'..='ヺ'|'ｦ'..='ﾟ')),
        Some("ko") => text.chars().any(|c| matches!(c, '가'..='힣'|'ᄀ'..='ᇿ')),
        Some("ru") => text.chars().any(|c| matches!(c, 'А'..='я' | 'Ё' | 'ё')),
        Some("th") => text.chars().any(|c| matches!(c, 'ก'..='ฮ')),
        Some("hi") => text.chars().any(|c| matches!(c, 'अ'..='ह')),
        Some("en" | "fr" | "de" | "es" | "it" | "pt") => {
            text.chars()
                .any(|c| c.is_ascii_alphabetic() || matches!(c, 'À'..='ɏ'))
                && !text
                    .chars()
                    .any(|c| matches!(c,'㐀'..='鿿'|'ぁ'..='ヿ'|'가'..='힣'))
        }
        _ => true,
    }
}

pub(super) fn merge(old: &mut Value, new: &Value, locks: &[String], force: bool, language: &str) {
    if let Some(rows) = new["_credits"].as_array().filter(|rows| !rows.is_empty()) {
        old["_credits"] = json!(rows);
    }
    if new.get("_setId").is_some() {
        old["_setId"] = new["_setId"].clone();
        old["_setMovie"] = new["_setMovie"].clone();
    }
    for key in catalog::FIELDS {
        let v = string(&new[key]);
        if v.is_empty() || locks.iter().any(|s| s == key) {
            continue;
        }
        let previous = string(&old[key]);
        let machine = old["_machine"][key] == old[key] && !previous.is_empty();
        // Keep reviewed text on screen until the updated foreign source has a
        // usable translation. The translation pass still receives the new raw value.
        if machine
            && old["_machineTarget"][key] == language
            && (old["_machineSource"][key] == v
                || (core_text(key)
                    && plausible_translation(language, &previous)
                    && !plausible_translation(language, &v)))
        {
            continue;
        }
        let localized = localized_field(language, key);
        let replace_number = key == &"episodeTitle" && ordinal(&previous) && !ordinal(&v);
        if key == &"episodeTitle" && ordinal(&v) && !previous.is_empty() && !ordinal(&previous) {
            continue;
        }
        if localized && !replace_number && chinese_text(&previous) && !chinese_field(new, key) {
            continue;
        }
        let official = (!localized || chinese_field(new, key)) && machine;
        if force
            || official
            || (*key == "summary" && new["_summarySource"].is_object())
            || (*key == "summary"
                && old["_automatic"] == true
                && old["wikidata"].is_string()
                && old["wikidata"] == new["wikidata"]
                && new["_briefSource"] == previous)
            || (*key == "still"
                && crate::poster::is_poster(&previous)
                && v.starts_with("https://image.tmdb.org/"))
            || replace_number
            || previous.is_empty()
            || (localized
                && key.starts_with("episode")
                && !super::super::japanese(&previous)
                && super::super::japanese(&v))
            || (localized && !chinese_text(&previous) && chinese_field(new, key))
            || matches!(
                *key,
                "rating"
                    | "votes"
                    | "tmdbScore"
                    | "tmdbVotes"
                    | "bangumiScore"
                    | "bangumiVotes"
                    | "episodeAirDate"
                    | "status"
                    | "ended"
            )
        {
            for marker in ["_machine", "_machineSource", "_machineTarget"] {
                if let Some(markers) = old.get_mut(marker).and_then(Value::as_object_mut) {
                    markers.remove(*key);
                }
            }
            old[key] = json!(v)
        }
    }
}

// Late-night anime may be indexed by broadcast day or calendar day. Only
// accept that offset for text when both premieres have the same offset.
fn shifted_episode(fields: &Value, other: &Value) -> bool {
    let delta = |key: &str| {
        let date = |v: &Value| NaiveDate::parse_from_str(&string(&v[key]), "%Y-%m-%d").ok();
        Some((date(fields)? - date(other)?).num_days())
    };
    !string(&fields["original"]).is_empty()
        && fields["original"] == other["original"]
        && matches!(delta("date"), Some(-1 | 1))
        && delta("date") == delta("episodeAirDate")
}

pub(super) fn combine(
    fields: &mut Value,
    other: &Value,
    provider: &str,
    language: &str,
    allow_shift: bool,
) -> bool {
    for key in ["imdb", "date"] {
        let a = string(&fields[key]);
        let b = string(&other[key]);
        let conflict = if key == "date" {
            a.get(..4) != b.get(..4)
        } else {
            a != b
        };
        if !a.is_empty() && !b.is_empty() && conflict {
            return false;
        }
    }
    let air = string(&fields["episodeAirDate"]);
    let other_air = string(&other["episodeAirDate"]);
    let same_episode = if !air.is_empty() && !other_air.is_empty() {
        // Bangumi sometimes omits leading zeros in month and day.
        NaiveDate::parse_from_str(&air, "%Y-%m-%d")
            .is_ok_and(|date| NaiveDate::parse_from_str(&other_air, "%Y-%m-%d") == Ok(date))
    } else {
        let title = string(&fields["episodeTitle"]);
        !title.is_empty() && title == string(&other["episodeTitle"])
    };
    let shifted = !same_episode && allow_shift && shifted_episode(fields, other);
    for &key in catalog::FIELDS {
        let candidate = string(&other[key]);
        let promote = localized_field(language, key)
            && chinese_field(other, key)
            && !chinese_field(fields, key);
        if !same_episode
            && !(shifted && promote)
            && matches!(
                key,
                "episodeTitle" | "episodeAirDate" | "episodeSummary" | "still"
            )
        {
            continue;
        }
        let preferred = match provider {
            "bangumi" => matches!(
                key,
                "voices" | "characters" | "tags" | "bangumiScore" | "bangumiVotes"
            ),
            "tvmaze" => key == "episodeAirDate",
            "tmdb" => matches!(
                key,
                "poster" | "backdrop" | "logo" | "still" | "gallery" | "tmdbScore" | "tmdbVotes"
            ),
            _ => false,
        };
        if !candidate.is_empty() && (preferred || promote || string(&fields[key]).is_empty()) {
            fields[key] = other[key].clone();
            if other["_zh"][key] == true {
                fields["_zh"][key] = json!(true);
            }
        }
    }
    true
}
