// Read only the SeekHead and its metadata targets. Unknown layouts and broken
// indexes fall back to the packet scanner. All offsets are relative to Segment.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

fn vint(input: &mut impl Read, id: bool) -> Option<u64> {
    let mut byte = [0];
    input.read_exact(&mut byte).ok()?;
    let extra = byte[0].leading_zeros();
    if extra >= 8 || (id && extra >= 4) {
        return None;
    }
    let mut n = u64::from(if id {
        byte[0]
    } else {
        byte[0] ^ (128 >> extra)
    });
    for _ in 0..extra {
        input.read_exact(&mut byte).ok()?;
        n = n * 256 + u64::from(byte[0]);
    }
    Some(n)
}

fn uint(data: &[u8]) -> Option<u64> {
    (1..=8)
        .contains(&data.len())
        .then(|| data.iter().fold(0, |n, b| n * 256 + u64::from(*b)))
}

fn fields(mut data: &[u8]) -> impl Iterator<Item = (u64, &[u8])> {
    std::iter::from_fn(move || {
        let id = vint(&mut data, true)?;
        let size = usize::try_from(vint(&mut data, false)?).ok()?;
        let (field, tail) = data.split_at_checked(size)?;
        data = tail;
        Some((id, field))
    })
}

fn value(data: &[u8], id: u64) -> Option<u64> {
    uint(fields(data).find(|f| f.0 == id)?.1)
}

fn element(f: &mut File, offset: u64, id: u64, limit: u64) -> Option<Vec<u8>> {
    f.seek(SeekFrom::Start(offset)).ok()?;
    if vint(f, true)? != id {
        return None;
    }
    let len = vint(f, false)?;
    if len > limit {
        return None;
    }
    let mut data = vec![0; len as usize];
    f.read_exact(&mut data).ok()?;
    Some(data)
}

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
    let video = fields(&tracks).find_map(|(id, entry)| {
        if id == 0xae && value(entry, 0x83) == Some(1) {
            value(entry, 0xd7)
        } else {
            None
        }
    })?;
    let cues = read(0x1c53bb6b, 16 << 20)?;
    points(&cues, video, scale, duration, origin)
}

fn points(cues: &[u8], video: u64, scale: f64, duration: f64, origin: f64) -> Option<Vec<f64>> {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_other_tracks_and_rejects_partial_indexes() {
        let mut cues = vec![];
        for (time, track) in [(0, 2), (4, 1), (6, 2), (10, 2)] {
            cues.extend([
                0xbb, 0x8b, 0xb3, 0x81, time, 0xb7, 0x86, 0xf7, 0x81, track, 0xf1, 0x81, 1,
            ]);
        }
        assert_eq!(points(&cues, 2, 1., 12., 0.), Some(vec![0., 6., 10., 12.]));
        assert!(points(&cues, 2, 1., 300., 0.).is_none());
        assert!(points(&cues[..9], 2, 1., 12., 0.).is_none());
        assert!(fields(&[0, 255]).next().is_none());
    }
}
