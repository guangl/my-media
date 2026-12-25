use super::ebml::{element, fields, value, video_track, vint};
use std::{
    fs::File,
    io::{Seek, SeekFrom},
};

pub(super) fn index(path: &str, duration: f64, origin: f64) -> Option<Vec<f64>> {
    let mut f = File::open(path).ok()?;
    element(&mut f, 0, 0x1a45dfa3, 4096)?;
    if vint(&mut f, true)? != 0x18538067 {
        return None;
    }
    vint(&mut f, false)?;
    let base = f.stream_position().ok()?;
    let head = element(&mut f, base, 0x114d9b74, 65536)?;
    let mut read = |id, limit| {
        let offset = fields(&head).find_map(|(k, entry)| {
            if k == 0x4dbb && value(entry, 0x53ab) == Some(id) {
                value(entry, 0x53ac)
            } else {
                None
            }
        })?;
        element(&mut f, base.checked_add(offset)?, id, limit)
    };
    let info = read(0x1549a966, 1 << 20)?;
    let scale = value(&info, 0x2ad7b1).unwrap_or(1_000_000) as f64 / 1e9;
    let tracks = read(0x1654ae6b, 4 << 20)?;
    let video = video_track(&tracks)?;
    let cues = read(0x1c53bb6b, 16 << 20)?;
    let limit = f.metadata().ok()?.len().checked_sub(base)?;
    let mut previous = 0;
    for (_, point) in fields(&cues).filter(|(k, _)| *k == 0xbb) {
        for (_, entry) in fields(point).filter(|(k, v)| *k == 0xb7 && value(v, 0xf7) == Some(video))
        {
            let offset = value(entry, 0xf1)?;
            if offset < previous || offset >= limit {
                return None;
            }
            if previous == 0 {
                f.seek(SeekFrom::Start(base + offset)).ok()?;
                if vint(&mut f, true)? != 0x1f43b675 {
                    return None;
                }
            }
            previous = offset;
        }
    }
    points(&cues, video, scale, duration, origin)
}

pub(super) fn points(
    cues: &[u8],
    video: u64,
    scale: f64,
    duration: f64,
    origin: f64,
) -> Option<Vec<f64>> {
    let mut result = vec![0.];
    for (id, point) in fields(cues) {
        if id != 0xbb
            || !fields(point).any(|(k, pos)| {
                k == 0xb7 && value(pos, 0xf7) == Some(video) && value(pos, 0xf1).is_some()
            })
        {
            continue;
        }
        let t = value(point, 0xb3)? as f64 * scale - origin;
        let last = *result.last()?;
        if t < last - 0.2 || t > last + 60. || result.len() >= 30000 {
            return None;
        }
        if t >= last + 4. && t < duration - 0.2 {
            result.push(t)
        }
    }
    if result.len() < 2 || duration - result.last()? > 60. {
        return None;
    }
    result.push(duration);
    Some(result)
}
