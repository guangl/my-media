use super::probe;
use crate::infrastructure::telemetry;
use crate::media::bandwidth::Source;
use cues::index;
use rebuild::rebuild;
use serde_json::Value;
use std::{fs::File, io::Read, time::Duration};
use tokio::time::timeout;

mod cues;
mod ebml;
mod rebuild;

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
    let _child = telemetry::Counter::enter(&telemetry::CHILDREN);
    let start = (origin + duration - 20.).max(0.);
    let out = timeout(
        Duration::from_secs(3),
        probe(Source::File(path))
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
    let dir = crate::infrastructure::cache::path();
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
#[path = "../../../../tests/app/playback/matroska/tests.rs"]
mod tests;
