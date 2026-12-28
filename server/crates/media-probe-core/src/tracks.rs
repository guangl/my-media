use serde_json::{Value, json};

pub fn script_tag(title: &str) -> Option<&'static str> {
    if ["简日", "簡日", "简英", "簡英"]
        .iter()
        .any(|s| title.contains(s))
    {
        Some("zh-Hans")
    } else if title.contains("繁日") || title.contains("繁英") {
        Some("zh-Hant")
    } else {
        None
    }
}

fn language(tracks: &[Value], audio: bool) -> Value {
    let kind = if audio { "audio" } else { "subtitle" };
    let mut unknown = false;
    for track in tracks.iter().filter(|s| s["codec_type"] == kind) {
        let tags = &track["tags"];
        let lang = tags["language"].as_str().unwrap_or("").to_ascii_lowercase();
        let title = tags["title"].as_str().unwrap_or("").to_ascii_lowercase();
        let chinese = matches!(
            lang.split(['-', '_']).next(),
            Some("zh" | "chi" | "zho" | "chs" | "cht" | "cmn" | "yue")
        );
        let yes = if audio {
            matches!(lang.as_str(), "cmn" | "zh-cn" | "zh_cn")
                || ["普通话", "普通話", "国语", "國語", "mandarin"]
                    .iter()
                    .any(|s| title.contains(s))
        } else {
            chinese
                || script_tag(&title).is_some()
                || ["中文", "简体", "簡體", "繁体", "繁體", "chinese"]
                    .iter()
                    .any(|s| title.contains(s))
        };
        if yes {
            return json!("yes");
        }
        unknown |=
            matches!(lang.as_str(), "" | "und" | "mul") || (audio && chinese && lang != "yue");
    }
    if unknown { Value::Null } else { json!("no") }
}

pub fn file_details(info: &mut Value, format: &Value, bytes: u64) {
    info["fileBytes"] = json!(bytes);
    if let Some(name) = format["format_name"].as_str().filter(|s| !s.is_empty()) {
        info["container"] = json!(name);
    }
    if let Some(rate) = bitrate(format) {
        info["bitrate"] = json!(rate);
    }
}

fn bitrate(stream: &Value) -> Option<u64> {
    stream["bit_rate"]
        .as_str()?
        .parse()
        .ok()
        .filter(|rate| *rate > 0)
}

pub fn describe(tracks: &[Value], duration: f64) -> Value {
    if tracks.is_empty() {
        return json!({});
    }
    let audio: Vec<_> = tracks
        .iter()
        .filter(|s| s["codec_type"] == "audio")
        .filter_map(|s| s["codec_name"].as_str())
        .collect();
    let mut info =
        json!({"audio":audio,"mandarin":language(tracks,true),"chinese":language(tracks,false)});
    let labels: Vec<_> = tracks
        .iter()
        .filter_map(|track| {
            let kind = match track["codec_type"].as_str()? {
                "audio" => "音轨",
                "subtitle" => "内封字幕",
                _ => return None,
            };
            let codec = track["codec_name"].as_str().unwrap_or("未知编码");
            let tags = &track["tags"];
            let mut label = format!("{kind} {codec}");
            for tag in ["language", "title"] {
                if let Some(value) = tags[tag].as_str().map(str::trim).filter(|v| !v.is_empty()) {
                    label.push(' ');
                    label.extend(value.chars().filter(|c| !c.is_control()).take(64));
                }
            }
            Some(label)
        })
        .collect();
    info["trackLabels"] = json!(labels);
    // Channel count and codec alone cannot prove an object-based mix.
    if tracks.iter().any(|t| {
        t["codec_type"] == "audio"
            && ["profile", "title"].iter().any(|field| {
                let value = if *field == "title" {
                    &t["tags"]["title"]
                } else {
                    &t["profile"]
                };
                value.as_str().is_some_and(|v| {
                    v.split(|c: char| !c.is_ascii_alphanumeric())
                        .any(|word| word.eq_ignore_ascii_case("atmos"))
                })
            })
    }) {
        info["atmos"] = json!("yes");
    }
    info["tracks"] = Value::Array(
        tracks
            .iter()
            .filter(|t| matches!(t["codec_type"].as_str(), Some("audio" | "subtitle")))
            .map(|t| {
                let mut track = json!({
                    "kind": t["codec_type"], "codec": t["codec_name"], "profile": t["profile"],
                    "language": t["tags"]["language"], "title": t["tags"]["title"],
                    "channels": t["channels"], "rate": t["sample_rate"], "bitrate": t["bit_rate"]
                });
                // A forced Chinese track counts for language statistics, but
                // cannot by itself establish full dialogue coverage.
                if t["codec_type"] == "subtitle" {
                    for key in ["forced", "comment", "hearing_impaired"] {
                        if let Some(flag) = t["disposition"][key].as_u64() {
                            track["disposition"][key] = json!(flag);
                        }
                    }
                }
                track
            })
            .collect(),
    );
    if duration.is_finite() && duration > 0. {
        info["duration"] = json!(duration);
    }
    if let Some(v) = tracks
        .iter()
        .find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1)
    {
        info["width"] = v["width"].clone();
        info["height"] = v["height"].clone();
        info["video"] = v["codec_name"].clone();
        if let Some(rate) = bitrate(v) {
            info["videoBitrate"] = json!(rate);
        }
        for (field, key) in [("pix_fmt", "pixelFormat"), ("profile", "videoProfile")] {
            if let Some(value) = v[field].as_str().filter(|s| !s.is_empty()) {
                info[key] = json!(value);
            }
        }
        // Preserve fractional rates exactly. Unknown or invalid rates stay absent.
        if let Some(rate) = v["avg_frame_rate"].as_str()
            && let Some((a, b)) = rate.split_once('/')
            && [a, b].iter().all(|n| n.parse::<u64>().is_ok_and(|n| n > 0))
        {
            info["frameRate"] = json!(rate);
        }
        info["hdr"] = match v["color_transfer"].as_str() {
            Some("smpte2084" | "arib-std-b67") => json!("yes"),
            Some("bt709" | "bt470bg" | "smpte170m" | "iec61966-2-1") => json!("no"),
            _ => Value::Null,
        };
        if let (Some(w), Some(h)) = (v["width"].as_u64(), v["height"].as_u64())
            && w > 0
            && h > 0
        {
            info["resolution"] = json!(if w >= 3840 || h >= 2160 {
                "4k"
            } else if w >= 1920 || h >= 1080 {
                "1080p"
            } else if w >= 1280 || h >= 720 {
                "720p"
            } else {
                "sd"
            });
        }
    }
    info
}
