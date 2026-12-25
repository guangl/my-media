use super::{
    Clusters,
    ebml::{element, uint, value, video_track, vint},
};
use std::{
    fs::File,
    io::{Read, Seek},
};

pub(super) type Reader = std::io::BufReader<File>;

fn header(f: &mut Reader, at: u64, limit: u64) -> Option<(u64, u64, u64)> {
    let delta = at as i64 - f.stream_position().ok()? as i64;
    f.seek_relative(delta).ok()?;
    let id = vint(f, true)?;
    let size = vint(f, false)?;
    let data = f.stream_position().ok()?;
    let end = data.checked_add(size)?;
    (end <= limit).then_some((id, data, end))
}

fn group(f: &mut Reader, mut pos: u64, end: u64, video: u64) -> Option<Option<i16>> {
    let mut key = None;
    for _ in 0..1024 {
        if pos == end {
            return Some(key);
        }
        let (id, _, next) = header(f, pos, end)?;
        if id == 0xfb {
            return Some(None);
        }
        if id == 0xa1 {
            key = block(f, next, video)?.map(|(t, _)| t);
        }
        pos = next;
    }
    None
}

fn block(f: &mut Reader, end: u64, video: u64) -> Option<Option<(i16, bool)>> {
    let track = vint(f, false)?;
    if f.stream_position().ok()? + 3 > end {
        return None;
    }
    if track != video {
        return Some(None);
    }
    let mut bytes = [0; 3];
    f.read_exact(&mut bytes).ok()?;
    Some(Some((
        i16::from_be_bytes([bytes[0], bytes[1]]),
        bytes[2] & 128 != 0,
    )))
}

// One independently decodable block per cluster suffices for segmentation.
// Skip payloads (including attachments), never infer keyframes from timestamps.
pub(super) fn cluster(
    f: &mut Reader,
    mut pos: u64,
    end: u64,
    video: u64,
    deep: bool,
) -> Option<Option<f64>> {
    let mut timestamp = None;
    let prefix = if deep { end } else { pos + 256 * 1024 };
    for _ in 0..1024 {
        if pos == end || pos >= prefix {
            return Some(None);
        }
        let (id, data, next) = header(f, pos, end)?;
        let key = match id {
            0xe7 => {
                if next - data > 8 {
                    return None;
                }
                let mut bytes = [0; 8];
                let buf = &mut bytes[..(next - data) as usize];
                f.read_exact(buf).ok()?;
                timestamp = Some(uint(buf)? as f64);
                None
            }
            0xa3 => match block(f, next, video)? {
                Some((_, false)) if deep => None,
                Some((_, false)) => return Some(None),
                Some((t, true)) => Some(t),
                None => None,
            },
            0xa0 => group(f, data, next, video)?,
            _ => None,
        };
        if let Some(relative) = key {
            return Some(Some(timestamp? + f64::from(relative)));
        }
        pos = next;
    }
    None
}

pub(super) fn rebuild(path: &str, duration: f64, origin: f64) -> Option<(Vec<f64>, Clusters)> {
    let mut f = File::open(path).ok()?;
    element(&mut f, 0, 0x1a45dfa3, 4096)?;
    if vint(&mut f, true)? != 0x18538067 {
        return None;
    }
    let size = vint(&mut f, false)?;
    let mut pos = f.stream_position().ok()?;
    let limit = f.metadata().ok()?.len().min(pos.checked_add(size)?);
    let began = std::time::Instant::now();
    let mut reader = Reader::with_capacity(4096, f);
    let mut scale = 0.001;
    let mut video = None;
    let mut first = None;
    let mut anchors = vec![];
    let mut points = vec![0.];
    let mut pending = Vec::new();
    for _ in 0..100000 {
        if began.elapsed().as_secs() >= 600 {
            return None;
        }
        if pos == limit {
            break;
        }
        let (id, data, end) = header(&mut reader, pos, limit)?;
        if matches!(id, 0x1549a966 | 0x1654ae6b) {
            if end - data > 4 << 20 {
                return None;
            }
            let mut buf = vec![0; (end - data) as usize];
            reader.read_exact(&mut buf).ok()?;
            if id == 0x1549a966 {
                scale = value(&buf, 0x2ad7b1).unwrap_or(1_000_000) as f64 / 1e9;
            } else {
                video = video_track(&buf)
            }
        } else if id == 0x1f43b675 {
            let start = *first.get_or_insert(pos);
            if anchors.is_empty() {
                anchors.push((0., start))
            }
            let ts = cluster(&mut reader, data, end, video?, false)?;
            if let Some(t) = ts.map(|ts| ts * scale - origin)
                && t >= points.last()? + 4.
                && t < duration - 0.2
            {
                if t - points.last()? > 60. {
                    pending.push((*points.last()?, t, anchors.last()?.1, pos));
                }
                if points.len() >= 30000 {
                    return None;
                }
                points.push(t);
                anchors.push((t, pos));
            }
        }
        pos = end;
    }
    if pos != limit {
        return None;
    }
    if duration - points.last()? > 60. {
        pending.push((*points.last()?, duration, anchors.last()?.1, limit));
    }
    // Muxers can place keyframes after predictive frames. Only revisit gaps
    // where using cluster prefixes alone would leave an unusable HLS segment.
    if !pending.is_empty() {
        for (mut last, until, mut at, stop) in pending {
            while at < stop {
                if began.elapsed().as_secs() >= 600 || anchors.len() >= 30000 {
                    return None;
                }
                let (id, data, end) = header(&mut reader, at, stop)?;
                if id == 0x1f43b675
                    && let Some(ts) = cluster(&mut reader, data, end, video?, true)?
                {
                    let t = ts * scale - origin;
                    if t >= last + 4. && t < until - 0.2 {
                        anchors.push((t, at));
                        last = t;
                    }
                }
                at = end;
            }
        }
        anchors.sort_by(|a, b| a.0.total_cmp(&b.0));
        points = anchors.iter().map(|a| a.0).collect();
        if duration - points.last()? > 60. || points.windows(2).any(|p| p[1] - p[0] > 60.) {
            return None;
        }
    }
    points.push(duration);
    Some((
        points,
        Clusters {
            header: first?,
            anchors,
            origin,
        },
    ))
}
