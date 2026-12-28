use super::{File, Item, disk, stale};
use crate::{
    infrastructure::db::{Result, invalid},
    infrastructure::resources,
    infrastructure::telemetry,
    library, media,
};
use media_format_core::Subtitle;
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
        if !media::same(self.video.to_str().ok_or_else(stale)?, &self.stamp)
            || resources::in_use(&self.video)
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
                    .is_some_and(|p| media::same(p, &i.fingerprint))
        })
    {
        return Err(stale());
    }
    let from = items.iter().find(|i| i.id == source).ok_or_else(stale)?;
    let to = items.iter().find(|i| i.id != source).ok_or_else(stale)?;
    let tracks = from.tracks.as_array().ok_or_else(stale)?;
    let plan =
        media_organizer_core::naming::attachment(tracks, index, &from.id, Subtitle::attachment)
            .ok_or_else(|| invalid("无法提取该轨道，请保留原版"))?;
    let target = to.path.with_extension(plan.suffix);
    if target.try_exists().map_err(|_| stale())? {
        return Err(invalid("外挂文件已经存在"));
    }
    let meta = from.path.symlink_metadata().map_err(|_| stale())?;
    Ok(File {
        path: from.path.clone(),
        item: None,
        stamp: media::version(&meta),
        bytes: meta.len(),
        allocated: Some(meta.blocks().saturating_mul(512)),
        links: meta.nlink(),
        destination_dir: Some(disk::destination_dir(&target)?),
        target: Some(target),
        track: Some(Track {
            video: to.path.clone(),
            stamp: to.fingerprint.clone(),
            stream: plan.stream,
            format: plan.format.into(),
            convert_text: plan.convert_text,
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
    let _child = telemetry::Counter::enter(&telemetry::CHILDREN);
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
