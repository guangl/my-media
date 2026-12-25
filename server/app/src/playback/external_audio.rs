//! Enumerate only same-stem companion files. Never accept a client filesystem path.
use super::{inspection::inspect, number};
use crate::media::{captions, version, video_extension};
use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;
use tokio::fs;
use tokio::time::timeout;

pub(super) struct Track {
    pub path: String,
    pub fingerprint: String,
    pub label: String,
    pub codec: String,
}

impl Track {
    pub fn valid(&self) -> bool {
        let p = Path::new(&self.path);
        p.canonicalize().is_ok_and(|v| v == p)
            && p.symlink_metadata()
                .is_ok_and(|m| m.is_file() && self.fingerprint == format!("{}:audio", version(&m)))
    }
}

async fn probe(path: &Path) -> Option<Track> {
    let filename = path.file_name()?.to_str()?;
    let meta = fs::symlink_metadata(path).await.ok()?;
    if !meta.is_file() || meta.len() == 0 || fs::canonicalize(path).await.ok()? != path {
        return None;
    }
    let info = inspect(path.to_str()?).await.ok()?;
    let mut streams = info["streams"]
        .as_array()?
        .iter()
        .filter(|v| v["codec_type"] == "audio");
    let stream = streams.next()?;
    if streams.next().is_some()
        || info["streams"].as_array()?.iter().any(|v| {
            v["codec_type"] == "video" && !matches!(v["codec_name"].as_str(), Some("mjpeg" | "png"))
        })
    {
        return None;
    }
    let codec = stream["codec_name"].as_str()?.to_owned();
    let mut label = format!("外挂 · {filename} · {codec}");
    for (key, unit, scale) in [
        ("channels", "ch", 1.),
        ("sample_rate", "Hz", 1.),
        ("bit_rate", "kbps", 1000.),
    ] {
        let n = number(&stream[key]) / scale;
        if n > 0. {
            label.push_str(&format!(" · {n:.0}{unit}"));
        }
    }
    Some(Track {
        path: path.to_str()?.to_owned(),
        fingerprint: format!("{}:audio", version(&meta)),
        label,
        codec,
    })
}

pub(super) async fn discover(video: &str) -> Vec<Track> {
    let mut tracks = Vec::new();
    let path = Path::new(video);
    let (Some(dir), Some(stem)) = (path.parent(), path.file_stem().and_then(|s| s.to_str())) else {
        return tracks;
    };
    let Ok(mut entries) = fs::read_dir(dir).await else {
        return tracks;
    };
    let mut candidates = Vec::new();
    let mut longer = HashSet::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|v| v.to_str()) else {
            continue;
        };
        if !name
            .strip_prefix(stem)
            .is_some_and(|tail| tail.starts_with('.'))
        {
            continue;
        }
        let Some((other, ext)) = name.rsplit_once('.') else {
            continue;
        };
        let ext = ext.to_ascii_lowercase();
        if other.len() > stem.len() && video_extension(&ext) {
            longer.insert(other.to_string());
        }
        if matches!(
            ext.as_str(),
            "aac"
                | "m4a"
                | "ac3"
                | "eac3"
                | "dts"
                | "flac"
                | "mp3"
                | "mka"
                | "wav"
                | "opus"
                | "ogg"
        ) && entry.file_type().await.is_ok_and(|t| t.is_file())
        {
            candidates.push(path);
        }
    }
    candidates.retain(|p| !captions::belongs_to_sibling(p, &longer));
    candidates.sort();
    // Malformed or slow companions must not prevent starting the original.
    let _ = timeout(Duration::from_secs(4), async {
        for candidate in candidates.into_iter().take(8) {
            if let Some(track) = probe(&candidate).await {
                tracks.push(track);
            }
        }
    })
    .await;
    tracks
}
