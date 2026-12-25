use super::{File, Playlist, resolve};
use std::{collections::HashSet, fmt::Write, path::Path};

fn lines(text: &str) -> Option<impl Iterator<Item = &str>> {
    let mut lines = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    (lines.next()? == "#EXTM3U").then_some(lines)
}

// Only muxed variants are self-contained. Never forward arbitrary URI attributes.
pub(super) fn variants(path: &Path, text: &str) -> Option<Vec<(u64, File)>> {
    let mut out = Vec::new();
    let mut next = None;
    let mut media = false;
    for line in lines(text)? {
        if let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            if media
                || next.is_some()
                || out.len() >= 16
                || attrs.contains("AUDIO=")
                || attrs.contains("SUBTITLES=")
            {
                return None;
            }
            next = Some(
                attrs
                    .split(',')
                    .find_map(|s| s.trim().strip_prefix("BANDWIDTH=")?.parse::<u64>().ok())?,
            );
        } else if line.starts_with("#EXT-X-MEDIA:") || line.starts_with("#EXT-X-SESSION-KEY:") {
            return None;
        } else if !line.starts_with('#') {
            if let Some(rate) = next.take() {
                out.push((rate, resolve(path, line, &["m3u8", "m3u"])?));
            } else if !out.is_empty() {
                return None;
            } else {
                media = true;
            }
        }
    }
    out.sort_by_key(|v| v.0);
    next.is_none().then_some(out)
}

pub(super) fn media(path: &Path, text: &str, remaining: &mut usize) -> Option<Playlist> {
    let mut segments = Vec::new();
    let mut init = None;
    let mut members = HashSet::new();
    let mut body = String::new();
    let mut bytes = 0u64;
    let mut duration = 0.;
    let mut longest = 1f64;
    let mut pending = None;
    let mut ended = false;
    for line in lines(text)? {
        if ended {
            return None;
        }
        if let Some(value) = line.strip_prefix("#EXTINF:") {
            let seconds = value.split(',').next()?.parse::<f64>().ok()?;
            if pending.is_some() || !(seconds > 0. && seconds <= 86400.) {
                return None;
            }
            pending = Some(seconds);
        } else if let Some(value) = line.strip_prefix("#EXT-X-MAP:") {
            if !segments.is_empty() || init.is_some() {
                return None;
            }
            let uri = value.strip_prefix("URI=\"")?.strip_suffix('"')?;
            let file = resolve(path, uri, &["mp4", "m4s"])?;
            bytes = file.bytes;
            members.insert(file.path.clone());
            init = Some(file);
            body.push_str("#EXT-X-MAP:URI=\"init.mp4\"\n");
        } else if line == "#EXT-X-DISCONTINUITY" {
            body.push_str("#EXT-X-DISCONTINUITY\n");
        } else if line == "#EXT-X-ENDLIST" {
            ended = true;
        } else if line.starts_with('#') {
            if line.starts_with("#EXT-X-KEY:") && line != "#EXT-X-KEY:METHOD=NONE"
                || line.starts_with("#EXT-X-BYTERANGE:")
                || line.starts_with("#EXT-X-STREAM-INF:")
                || line.contains("URI=")
                || line == "#EXT-X-GAP"
            {
                return None;
            }
        } else {
            *remaining = remaining.checked_sub(1)?;
            let seconds = pending.take()?;
            let ext = if init.is_some() { "m4s" } else { "ts" };
            let file = resolve(
                path,
                line,
                if init.is_some() {
                    &["m4s", "mp4"]
                } else {
                    &["ts", "m2ts"]
                },
            )?;
            if members.insert(file.path.clone()) {
                bytes = bytes.checked_add(file.bytes)?;
            }
            duration += seconds;
            longest = longest.max(seconds);
            writeln!(body, "#EXTINF:{seconds},\n{}.{ext}", segments.len()).ok()?;
            segments.push(file);
        }
    }
    if !ended || pending.is_some() || segments.is_empty() {
        return None;
    }
    let body = format!(
        "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-TARGETDURATION:{}\n{body}#EXT-X-ENDLIST\n",
        longest.ceil()
    );
    Some(Playlist {
        segments,
        init,
        body,
        duration,
        bytes,
        members,
    })
}
