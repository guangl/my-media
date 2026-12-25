use base64::{Engine, engine::general_purpose::STANDARD};
use media_format_core::Subtitle;
use serde_json::Value;
use sha2::{Digest, Sha256};

fn rank(label: &str) -> Option<u8> {
    let label = label.to_lowercase();
    if crate::media::captions::chinese(&label) != "yes"
        || [
            "commentary",
            "hearing impaired",
            "hearing_impaired",
            "sdh",
            "解说",
            "解說",
            "听障",
            "聽障",
            "注释",
            "註釋",
        ]
        .iter()
        .any(|tag| label.contains(tag))
    {
        return None;
    }
    let mut words = label.split(|c: char| !c.is_alphanumeric());
    Some(
        if label.contains(['简', '簡'])
            || words
                .clone()
                .any(|s| matches!(s, "chs" | "hans" | "cn" | "sc" | "gb"))
        {
            0
        } else if label.contains('繁')
            || words.any(|s| matches!(s, "cht" | "hant" | "tw" | "tc" | "big5"))
        {
            2
        } else {
            1
        },
    )
}

pub(in crate::playback) fn automatic(mode: &str, names: &[String], streams: &[Value]) -> String {
    if mode == "off" {
        return "no".into();
    }
    let external = names
        .iter()
        .enumerate()
        .filter_map(|(i, name)| Some((rank(name)?, true, i)));
    let embedded = streams
        .iter()
        .filter(|s| s["codec_type"] == "subtitle")
        .enumerate()
        .filter_map(|(i, s)| {
            if s["disposition"]["hearing_impaired"] == 1
                || s["disposition"]["comment"] == 1
                || s["codec_name"].as_str().and_then(Subtitle::codec).is_none()
            {
                return None;
            }
            let tags = &s["tags"];
            let label = format!(
                "{} {}",
                tags["language"].as_str().unwrap_or_default(),
                tags["title"].as_str().unwrap_or_default()
            );
            Some((rank(&label)?, false, i))
        });
    match external.chain(embedded).min_by_key(|entry| entry.0) {
        // Match SessionInfo.sidecarKey. Identical files tie, so the first occurrence wins.
        Some((_, true, i)) => format!(
            "external-0-{}",
            STANDARD.encode(Sha256::digest(names[i].as_bytes()))
        ),
        Some((_, false, i)) => (i + 1).to_string(),
        None => "no".into(),
    }
}
