use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

pub mod tracks;

// Type 5 carries optional unregistered user data. A truncated encoder
// annotation alone does not imply a truncated container or video slice.
pub fn probe_error(stderr: &[u8], video: &str) -> bool {
    static SEI: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\[h264 @ 0x[0-9a-fA-F]+\] SEI type 5 size [0-9]+ truncated at [0-9]+$")
            .unwrap()
    });
    !stderr.is_empty()
        && (video != "h264"
            || String::from_utf8_lossy(stderr)
                .lines()
                .any(|line| !SEI.is_match(line)))
}

// The supported raw demuxers emit one packet per picture. No container timestamps.
pub fn elementary_duration(video: &Value) -> Option<f64> {
    let (num, den) = video["r_frame_rate"].as_str()?.split_once('/')?;
    let packets = video["nb_read_packets"].as_str()?.parse::<u64>().ok()?;
    let seconds =
        packets as f64 * den.parse::<u32>().ok()? as f64 / num.parse::<u32>().ok()? as f64;
    (seconds.is_finite() && seconds > 0.).then_some(seconds)
}

pub fn vision_profile(video: &Value) -> Option<u64> {
    video["side_data_list"]
        .as_array()?
        .iter()
        .find_map(|v| v["dv_profile"].as_u64())
}

pub fn hdr_format(video: &Value) -> &'static str {
    if vision_profile(video).is_some()
        || matches!(video["codec_tag_string"].as_str(), Some("dvhe" | "dvh1"))
    {
        return "Dolby Vision";
    }
    if has_plus(video) {
        return "HDR10+";
    }
    match video["color_transfer"].as_str() {
        Some("smpte2084") => "PQ",
        Some("arib-std-b67") => "HLG",
        _ => "",
    }
}

pub fn has_plus(frame: &Value) -> bool {
    frame["side_data_list"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["side_data_type"].as_str())
        .any(|v| v.contains("HDR10+") || v.contains("2094-40"))
}

#[cfg(test)]
mod tests;
