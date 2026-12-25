//! Session-owned, seekable media for AVPlayer. Never replace the library original.
use super::{external_audio::Track, inspection::probe_bytes, network, process};
use crate::{
    db::{Result, invalid},
    media,
};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tempfile::TempDir;
use tokio::{process::Command, sync::Semaphore, time::timeout};

static PREPARING: Semaphore = Semaphore::const_new(2);

pub(super) enum Audio {
    All,
    Embedded(usize),
    External,
}

#[derive(Default)]
pub(super) struct Assets {
    directory: Option<TempDir>,
    pub(super) video: Option<(String, String)>,
}

impl Assets {
    fn output(&mut self, name: &str) -> Result<PathBuf> {
        if self.directory.is_none() {
            self.directory =
                Some(tempfile::tempdir().map_err(|_| invalid("无法创建兼容媒体目录"))?);
        }
        let root = self
            .directory
            .as_ref()
            .unwrap()
            .path()
            .canonicalize()
            .map_err(|_| invalid("无法读取兼容媒体目录"))?;
        Ok(root.join(name))
    }

    pub(super) async fn prepare(
        &mut self,
        source: &str,
        codec: &str,
        audio: Audio,
        companions: &[Track],
        duration: f64,
    ) -> Result<()> {
        let _permit = PREPARING
            .try_acquire()
            .map_err(|_| invalid("兼容转换繁忙，请稍后重试"))?;
        let file = self.output("compatible.mp4")?;
        let mut cmd = process("ffmpeg");
        if source.starts_with("http://127.0.0.1:") {
            network(&mut cmd);
        }
        cmd.args(["-i", source]);
        for track in companions {
            if !track.valid() {
                return Err(invalid("外挂音轨已变化"));
            }
            cmd.args(["-protocol_whitelist", "file", "-i", &track.path]);
        }
        cmd.args(["-map", "0:V:0", "-map_chapters", "-1"]);
        match audio {
            Audio::External => {
                cmd.args(["-map", "1:a:0"]);
            }
            Audio::Embedded(index) => {
                cmd.args(["-map", &format!("0:a:{index}")]);
            }
            Audio::All => {
                cmd.args(["-map", "0:a?"]);
                for index in 1..=companions.len() {
                    cmd.args(["-map", &format!("{index}:a:0")]);
                }
            }
        }
        match codec {
            "h264" => {
                cmd.args(["-c:v", "copy"]);
            }
            "hevc" => {
                cmd.args(["-c:v", "copy", "-tag:v", "hvc1", "-strict", "unofficial"]);
            }
            _ => {
                cmd.args([
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-threads",
                    "2",
                    "-pix_fmt",
                    "yuv420p",
                    "-vf",
                    "pad=ceil(iw/2)*2:ceil(ih/2)*2",
                ]);
            }
        }
        cmd.args([
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            // Reconcile discontinuities against source timestamps without shifting intentional offsets.
            "-af",
            "aresample=async=1000",
            "-t",
            &duration.to_string(),
            "-movflags",
            "+faststart",
        ])
        .arg(&file);
        if !success(cmd, 540).await {
            return Err(invalid("无法生成 Apple 兼容副本，请检查编码和可用空间"));
        }
        // Resume can span multiple sessions. Validate the actual bytes, since
        // remuxing creates a different inode on each retry.
        let tag = tokio::task::spawn_blocking(move || {
            let mut input = std::fs::File::open(&file)?;
            let mut hash = blake3::Hasher::new();
            std::io::copy(&mut input, &mut hash)?;
            Ok::<_, std::io::Error>((
                file.to_string_lossy().into_owned(),
                format!(
                    "{}:prepared:{}",
                    media::version(&input.metadata()?),
                    hash.finalize()
                ),
            ))
        })
        .await
        .ok()
        .and_then(|v| v.ok())
        .ok_or_else(|| invalid("无法校验兼容副本"))?;
        self.video = Some(tag);
        Ok(())
    }

    async fn extract(
        &mut self,
        source: &str,
        stream: &Value,
        index: usize,
        slot: usize,
    ) -> Option<PathBuf> {
        let (ext, encoder) = match stream["codec_name"].as_str()? {
            "hdmv_pgs_subtitle" => ("sup", "copy"),
            "ass" | "ssa" => ("ass", "ass"),
            "subrip" | "webvtt" | "mov_text" | "text" => ("srt", "srt"),
            _ => return None,
        };
        let lang = stream["tags"]["language"]
            .as_str()
            .filter(|s| s.len() <= 16 && s.bytes().all(|v| v.is_ascii_alphanumeric()))
            .unwrap_or("und");
        let path = self.output(&format!("track-{slot}.{lang}.{ext}")).ok()?;
        let mut cmd = process("ffmpeg");
        cmd.args([
            "-i",
            source,
            "-map",
            &format!("0:s:{index}"),
            "-c:s",
            encoder,
            "-fs",
            if ext == "sup" { "134217728" } else { "8388608" },
        ])
        .arg(&path);
        (success(cmd, 45).await && path.metadata().is_ok_and(|m| m.len() > 0)).then_some(path)
    }

    pub(super) async fn captions(
        &mut self,
        paths: &mut Vec<PathBuf>,
        embedded: Option<(&str, &[Value])>,
    ) {
        let mut inputs = Vec::new();
        paths.retain(|path| {
            if path
                .extension()
                .is_some_and(|v| v.eq_ignore_ascii_case("mks"))
            {
                inputs.push(path.clone());
                false
            } else {
                true
            }
        });
        for path in inputs {
            if path.canonicalize().ok().as_deref() != Some(Path::new(&path)) {
                continue;
            }
            let Some(source) = path.to_str() else {
                continue;
            };
            if let Ok(data) = probe_bytes(source).await
                && let Ok(info) = serde_json::from_slice::<Value>(&data)
                && let Some(streams) = info["streams"].as_array()
            {
                self.tracks(paths, source, streams).await;
            }
        }
        if let Some((source, streams)) = embedded {
            self.tracks(paths, source, streams).await;
        }
    }

    async fn tracks(&mut self, paths: &mut Vec<PathBuf>, source: &str, streams: &[Value]) {
        for (i, s) in streams
            .iter()
            .filter(|s| s["codec_type"] == "subtitle")
            .enumerate()
        {
            if paths.len() >= 32 {
                break;
            }
            if let Some(track) = self.extract(source, s, i, paths.len()).await {
                paths.push(track);
            }
        }
    }
}

async fn success(mut cmd: Command, seconds: u64) -> bool {
    matches!(timeout(Duration::from_secs(seconds),cmd.status()).await, Ok(Ok(status)) if status.success())
}
