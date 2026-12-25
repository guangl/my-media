use regex::Regex;
use serde_json::{Value, json};
use std::{collections::HashSet, sync::LazyLock};

pub mod naming;

static EDITION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)导演剪辑|加长版?|剧场版|院线版|未删减|director['’]?s[ ._-]*cut|extended|theatrical|unrated|uncut").unwrap()
});

const REASONS: [&str; 10] = [
    "resolution",
    "hdr",
    "chinese_subtitles",
    "audio_languages",
    "lossless",
    "channels",
    "sample_rate",
    "audio_bitrate",
    "track_count",
    "average_bitrate",
];

fn number(value: &Value) -> u64 {
    value
        .as_u64()
        .or_else(|| value.as_str()?.parse().ok())
        .unwrap_or_default()
}

fn score(file: &Value, same_codec: bool) -> Option<[u64; REASONS.len()]> {
    let info = &file["info"];
    let pixels = info["width"]
        .as_u64()?
        .checked_mul(info["height"].as_u64()?)?;
    if pixels == 0 {
        return None;
    }
    let tracks = info["tracks"].as_array().map_or(&[][..], Vec::as_slice);
    let mut languages = HashSet::new();
    let mut lossless = false;
    let mut maxima = [0; 3];
    for track in tracks.iter().filter(|t| t["kind"] == "audio") {
        if let Some(language) = track["language"]
            .as_str()
            .filter(|v| !matches!(*v, "" | "und"))
        {
            languages.insert(language);
        }
        let codec = track["codec"]
            .as_str()
            .unwrap_or_default()
            .to_ascii_lowercase();
        lossless |= ["flac", "alac", "truehd", "pcm_"]
            .iter()
            .any(|prefix| codec.starts_with(prefix));
        for (max, key) in maxima.iter_mut().zip(["channels", "rate", "bitrate"]) {
            *max = (*max).max(number(&track[key]));
        }
    }
    // Quantize to 100 kb/s and compare only within the same video codec.
    let bitrate = if same_codec {
        (number(&file["bytes"]) as f64 * 8.0 / info["duration"].as_f64()? / 100_000.0).round()
            as u64
    } else {
        0
    };
    Some([
        pixels,
        u64::from(info["hdr"] == "yes"),
        u64::from(info["chinese"] == "yes" || info["sidecar"] == "yes"),
        languages.len() as u64,
        u64::from(lossless),
        maxima[0],
        maxima[1],
        maxima[2],
        tracks.len() as u64,
        bitrate,
    ])
}

fn recommend(files: &[Value]) -> Option<Value> {
    let first = files.first()?;
    let mut shortest = f64::INFINITY;
    let mut longest = 0.0_f64;
    for file in files {
        let length = file["info"]["duration"].as_f64()?;
        shortest = shortest.min(length);
        longest = longest.max(length);
        if length <= 0.0 || longest - shortest > 1.0 || file["edition"] != first["edition"] {
            return None;
        }
    }
    let valid: Vec<_> = files.iter().filter(|f| f["problem"] == "").collect();
    let codec = &valid.first()?["info"]["video"];
    let same_codec = codec.as_str().is_some_and(|v| !v.is_empty())
        && valid.iter().all(|f| f["info"]["video"] == *codec);
    let mut ranked = Vec::with_capacity(valid.len());
    for file in valid {
        ranked.push((score(file, same_codec)?, &file["id"]));
    }
    ranked.sort_unstable_by_key(|entry| entry.0);
    let (best, id) = ranked.pop()?;
    // The first difference with the runner-up explains the decisive criterion.
    let reason = match ranked.last() {
        None => "integrity",
        Some((second, _)) => REASONS[best.iter().zip(second).position(|(a, b)| a != b)?],
    };
    Some(json!({"id":id,"reason":reason}))
}

pub fn assess(group: &mut Value) {
    let exact = group["kind"] == "exact";
    let Some(files) = group["files"].as_array_mut() else {
        return;
    };
    for file in files.iter_mut() {
        if let Some(label) = file["path"].as_str().and_then(|path| EDITION.find(path)) {
            file["edition"] = label.as_str().to_lowercase().into();
        }
    }
    if !exact
        && files.len() > 1
        && let Some(keep) = recommend(files)
    {
        group["recommendation"] = keep;
    }
}

#[cfg(test)]
mod tests;
