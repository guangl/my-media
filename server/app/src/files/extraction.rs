use super::{File, Item, disk, stale};
use crate::{
    db::{Result, invalid},
    library, metrics, playback, scanner,
};
use serde::{Deserialize, Serialize};
use std::{
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tempfile::NamedTempFile;
use tokio::{process::Command, time::timeout};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Track {
    video: PathBuf,
    stamp: String,
    stream: String,
    format: String,
    #[serde(default)]
    convert_text: bool,
}

impl Track {
    pub(super) fn validate(&self, protected: &[PathBuf]) -> Result<()> {
        if !scanner::same(self.video.to_str().ok_or_else(stale)?, &self.stamp)
            || playback::live::in_use(&self.video)
            || protected.iter().any(|p| self.video.starts_with(p))
        {
            return Err(invalid("关联视频已更改、正在播放或受下载器保护"));
        }
        Ok(())
    }
}

pub(super) fn plan(items: &[Item], source: &str, index: usize) -> Result<File> {
    if items.len() != 2
        || items.iter().any(|i| {
            !i.valid
                || !i.path.starts_with(&i.root)
                || i.root.to_str().and_then(library::check_root).is_none()
                || !i
                    .path
                    .to_str()
                    .is_some_and(|p| scanner::same(p, &i.fingerprint))
        })
    {
        return Err(stale());
    }
    let from = items.iter().find(|i| i.id == source).ok_or_else(stale)?;
    let to = items.iter().find(|i| i.id != source).ok_or_else(stale)?;
    let tracks = from.tracks.as_array().ok_or_else(stale)?;
    let track = tracks.get(index).ok_or_else(stale)?;
    let kind = &track["kind"];
    let number = tracks[..index]
        .iter()
        .filter(|t| &t["kind"] == kind)
        .count();
    let (prefix, format, extension) = match (kind.as_str(), track["codec"].as_str()) {
        (Some("audio"), Some(_)) => ("a", "matroska", "mka"),
        (Some("subtitle"), Some("subrip" | "mov_text" | "text" | "microdvd" | "sami")) => {
            ("s", "srt", "srt")
        }
        (Some("subtitle"), Some("ass" | "ssa")) => ("s", "ass", "ass"),
        (Some("subtitle"), Some("webvtt")) => ("s", "webvtt", "vtt"),
        (Some("subtitle"), Some("hdmv_pgs_subtitle")) => ("s", "sup", "sup"),
        (Some("subtitle"), Some("dvd_subtitle" | "dvb_subtitle" | "hdmv_text_subtitle")) => {
            ("s", "matroska", "mks")
        }
        _ => return Err(invalid("无法提取该轨道，请保留原版")),
    };
    let language = track["language"]
        .as_str()
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 16
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        .unwrap_or("und");
    let target = to.path.with_extension(format!(
        "{language}.{}-{prefix}{number}.{extension}",
        from.id
    ));
    if target.try_exists().map_err(|_| stale())? {
        return Err(invalid("外挂文件已经存在"));
    }
    let meta = from.path.symlink_metadata().map_err(|_| stale())?;
    Ok(File {
        path: from.path.clone(),
        item: None,
        stamp: scanner::version(&meta),
        bytes: meta.len(),
        allocated: Some(meta.blocks().saturating_mul(512)),
        links: meta.nlink(),
        destination_dir: Some(disk::destination_dir(&target)?),
        target: Some(target),
        track: Some(Track {
            video: to.path.clone(),
            stamp: to.fingerprint.clone(),
            stream: format!("0:{prefix}:{number}"),
            format: format.into(),
            convert_text: format == "srt" && track["codec"] != "subrip",
        }),
    })
}

pub(super) async fn extract(file: &File) -> Result<NamedTempFile> {
    let track = file.track.as_ref().ok_or_else(stale)?;
    let dir = file
        .target
        .as_deref()
        .and_then(Path::parent)
        .ok_or_else(stale)?;
    let failed = |_| invalid("无法创建外挂文件，请检查权限和剩余空间");
    let output = NamedTempFile::new_in(dir).map_err(failed)?;
    let _child = metrics::Counter::enter(&metrics::CHILDREN);
    let status = timeout(
        Duration::from_secs(900),
        Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-xerror",
                "-protocol_whitelist",
                "file",
                "-i",
            ])
            .arg(&file.path)
            .args([
                "-map",
                &track.stream,
                "-c",
                if track.convert_text { "srt" } else { "copy" },
                "-f",
                &track.format,
                "pipe:1",
            ])
            .stdout(output.as_file().try_clone().map_err(failed)?)
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status(),
    )
    .await
    .map_err(|_| invalid("提取轨道超时"))?
    .map_err(failed)?;
    if !status.success() || output.as_file().metadata().map_err(failed)?.len() == 0 {
        return Err(invalid("轨道无法提取，请保留原文件"));
    }
    output.as_file().sync_all().map_err(failed)?;
    Ok(output)
}
