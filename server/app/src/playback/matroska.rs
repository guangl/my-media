use super::probe;
use crate::metrics;
use serde_json::Value;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::time::Duration;
use tokio::time::timeout;

// Container and track tags can include unselected audio or a trailing subtitle.
// Bound both work and output. A partial tail must never truncate the playlist.
const PACKET_LIMIT: usize = 8192;

pub(super) async fn playable_end(
    path: &str,
    streams: &[Value],
    audio: usize,
    duration: f64,
    origin: f64,
) -> Option<f64> {
    let video_index = streams.iter().position(|s| s["codec_type"] == "video")?;
    let audio_index = streams
        .iter()
        .enumerate()
        .filter(|(_, s)| s["codec_type"] == "audio")
        .nth(audio)?
        .0;
    let _child = metrics::Counter::enter(&metrics::CHILDREN);
    let start = (origin + duration - 20.).max(0.);
    let out = timeout(
        Duration::from_secs(3),
        probe(path)
            .args([
                "-read_intervals",
                &format!("{start}%+#{PACKET_LIMIT}"),
                "-show_entries",
                "packet=stream_index,pts_time,duration_time",
                "-of",
                "csv=p=0",
                "-i",
                path,
            ])
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !out.status.success() || !out.stderr.is_empty() {
        return None;
    }
    let end = packet_end(
        std::str::from_utf8(&out.stdout).ok()?,
        video_index,
        audio_index,
    )?;
    (end > start && end > origin).then_some(end - origin)
}

pub(super) fn packet_end(rows: &str, video: usize, audio: usize) -> Option<f64> {
    let mut ends = [None::<f64>; 2];
    for (n, row) in rows.lines().enumerate() {
        if n + 1 >= PACKET_LIMIT {
            return None;
        }
        let mut fields = row.split(',');
        let index = fields.next()?.parse::<usize>().ok()?;
        let Some(slot) = [video, audio].iter().position(|v| *v == index) else {
            continue;
        };
        let pts = fields.next()?.parse::<f64>().ok()?;
        let span = fields.next()?.parse::<f64>().ok()?;
        let end = pts + span;
        if !end.is_finite() || span <= 0. {
            return None;
        }
        ends[slot] = Some(ends[slot].map_or(end, |old| old.max(end)));
    }
    Some(ends[0]?.max(ends[1]?))
}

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

fn index(path: &str, duration: f64, origin: f64) -> Option<Vec<f64>> {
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

fn video_track(tracks: &[u8]) -> Option<u64> {
    fields(tracks).find_map(|(id, entry)| {
        if id == 0xae && value(entry, 0x83) == Some(1) {
            value(entry, 0xd7)
        } else {
            None
        }
    })
}
// Cluster offsets are absolute. The header supplies Tracks and codec private
// data to a non-seekable demuxer, even when playback starts hours into a file.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Clusters {
    header: u64,
    anchors: Vec<(f64, u64)>,
    origin: f64,
}

pub(super) struct Slice {
    pub header: u64,
    pub offset: u64,
    pub length: u64,
}
impl Clusters {
    pub(super) fn input(
        &self,
        cmd: &mut tokio::process::Command,
        time: f64,
        end: f64,
        absolute: bool,
    ) -> Slice {
        let i = self.anchors.partition_point(|(t, _)| *t <= time + 0.00001);
        // Prime DTS reconstruction with the preceding GOP. Starting exactly at
        // an open GOP can shift leading B-frames by one frame.
        let offset = self.anchors[i.saturating_sub(if absolute { 2 } else { 1 })].1;
        cmd.stdin(std::process::Stdio::piped()).args([
            "-copyts",
            "-itsoffset",
            &(-self.origin - if absolute { 0. } else { time }).to_string(),
            "-f",
            "matroska",
            "-i",
            "pipe:0",
        ]);
        let next = self.anchors.partition_point(|(t, _)| *t <= end);
        let limit = self.anchors.get(next).map_or(u64::MAX, |a| a.1);
        Slice {
            header: self.header,
            offset,
            length: limit.saturating_sub(offset),
        }
    }
}

type Reader = std::io::BufReader<File>;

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
fn cluster(f: &mut Reader, mut pos: u64, end: u64, video: u64, deep: bool) -> Option<Option<f64>> {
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

fn rebuild(path: &str, duration: f64, origin: f64) -> Option<(Vec<f64>, Clusters)> {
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

pub(crate) fn lookup(
    path: &str,
    version: &str,
    duration: f64,
    origin: f64,
) -> Option<(Vec<f64>, Option<Clusters>)> {
    if let Some(p) = index(path, duration, origin) {
        return Some((p, None));
    }
    let key = blake3::hash(format!("cluster-v1:{path}:{version}:{duration}:{origin}").as_bytes());
    let dir = crate::cache::path();
    let dest = dir.join(format!("{key}.clusters"));
    if let Ok(f) = File::open(&dest)
        && let Ok(c) = serde_json::from_reader::<_, Clusters>(f.take(2 << 20))
        && c.origin == origin
        && c.anchors.first() == Some(&(0., c.header))
        && c.anchors.len() <= 30000
        && c.anchors
            .windows(2)
            .all(|w| w[0].0 < w[1].0 && w[0].1 <= w[1].1)
        && c.anchors.last()?.0 < duration
    {
        let mut points: Vec<_> = c.anchors.iter().map(|a| a.0).collect();
        points.push(duration);
        return Some((points, Some(c)));
    }
    let (points, c) = rebuild(path, duration, origin)?;
    if let Ok(mut tmp) = tempfile::NamedTempFile::new_in(dir)
        && serde_json::to_writer(&mut tmp, &c).is_ok()
    {
        let _ = tmp.persist(dest);
    }
    Some((points, Some(c)))
}

#[cfg(test)]
mod tests {
    use super::*;
    // Tiny Segment with one video track and no SeekHead. Timestamps use the
    // default millisecond scale and a predictive frame hides the middle key.
    fn sample(clusters: &[(u16, bool)]) -> tempfile::NamedTempFile {
        let mut segment = vec![
            0x16, 0x54, 0xae, 0x6b, 0x88, 0xae, 0x86, 0xd7, 0x81, 1, 0x83, 0x81, 1,
        ];
        for &(time, predictive) in clusters {
            let [high, low] = time.to_be_bytes();
            let mut data = vec![0xe7, 0x82, high, low];
            if predictive {
                data.extend([0xa3, 0x84, 0x81, 0, 0, 0]);
            }
            data.extend([0xa0, 0x86, 0xa1, 0x84, 0x81, 0, 0, 0]);
            segment.extend([0x1f, 0x43, 0xb6, 0x75, 0x80 | data.len() as u8]);
            segment.extend(data);
        }
        let mut bytes = vec![
            0x1a,
            0x45,
            0xdf,
            0xa3,
            0x80,
            0x18,
            0x53,
            0x80,
            0x67,
            0x80 | segment.len() as u8,
        ];
        bytes.extend(segment);
        let mut file = tempfile::NamedTempFile::new().unwrap();
        std::io::Write::write_all(&mut file, &bytes).unwrap();
        file
    }

    #[test]
    fn rebuilds_internal_and_trailing_gaps_without_inventing_keyframes() {
        let file = sample(&[(0, false), (32000, true), (64000, false)]);
        let path = file.path().to_str().unwrap();
        let (times, index) = rebuild(path, 70., 0.).unwrap();
        assert_eq!(times, [0., 32., 64., 70.]);
        assert_eq!(index.anchors.len(), 3);
        let mut cmd = tokio::process::Command::new("ffmpeg");
        let preview = index.input(&mut cmd, 32., 33., false);
        assert_eq!(preview.offset, index.anchors[1].1);
        assert_eq!(preview.offset + preview.length, index.anchors[2].1);
        let file = sample(&[(0, false), (32000, true)]);
        let path = file.path().to_str().unwrap();
        assert_eq!(rebuild(path, 65., 0.).unwrap().0, [0., 32., 65.]);
        assert!(rebuild(path, 100., 0.).is_none());
    }

    #[test]
    fn referenced_groups_and_malformed_blocks_are_not_seek_targets() {
        for (bytes, expected) in [
            (
                vec![
                    0xe7, 0x81, 0, 0xa0, 0x89, 0xa1, 0x84, 0x81, 0, 0, 0, 0xfb, 0x81, 1,
                ],
                Some(None),
            ),
            (vec![0xe7, 0x81, 0, 0xa3, 0x83, 0x81, 0, 0], None),
            (vec![0xe7, 0x89, 0, 0, 0, 0, 0, 0, 0, 0, 0], None),
        ] {
            let mut file = tempfile::tempfile().unwrap();
            std::io::Write::write_all(&mut file, &bytes).unwrap();
            assert_eq!(
                cluster(&mut Reader::new(file), 0, bytes.len() as u64, 1, true),
                expected
            );
        }
    }

    #[test]
    fn ignores_audio_and_predictive_blocks_and_honors_signed_offsets() {
        let bytes = [
            0xe7, 0x81, 100, 0xa3, 0x84, 0x81, 0, 1, 128, 0xa3, 0x84, 0x82, 0, 2, 0, 0xa3, 0x84,
            0x82, 255, 253, 128,
        ];
        let mut file = tempfile::tempfile().unwrap();
        std::io::Write::write_all(&mut file, &bytes).unwrap();
        let mut reader = Reader::new(file);
        let end = bytes.len() as u64;
        assert_eq!(cluster(&mut reader, 0, end, 2, false), Some(None));
        assert_eq!(cluster(&mut reader, 0, end, 2, true), Some(Some(97.)));
        assert_eq!(cluster(&mut reader, 0, end - 1, 2, true), None);
    }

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
