//! Private per-recording checkpoints. No media paths or dialogue in file names.
use crate::subtitles::Task;
use std::{
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};
use subtitle_core::Work;
use subtitle_core::providers;
use subtitle_core::transcription::{CONTEXT, STEP};
use tempfile::NamedTempFile;
use tokio::fs;

const BAD: &str = "无法保存转写断点，请检查应用数据目录";
const TTL: Duration = Duration::from_secs(7 * 86400);

pub(super) fn key(task: &Task, model: &str, version: &str) -> String {
    let mut hash = blake3::Hasher::new();
    for field in [
        "whisper-v1:0:a:0:16k:auto",
        &task.item_id,
        &task.file_id,
        &task.version,
        &task.language,
        model,
        version,
    ] {
        hash.update(field.as_bytes()).update(&[0]);
    }
    hash.update(&task.duration.to_le_bytes())
        .update(&STEP.to_le_bytes())
        .update(&CONTEXT.to_le_bytes())
        .finalize()
        .to_hex()
        .to_string()
}

async fn private_dir(path: &Path) -> Work<()> {
    let mut dir = fs::DirBuilder::new();
    if let Err(error) = dir.mode(0o700).create(path).await
        && error.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(BAD);
    }
    if !fs::symlink_metadata(path).await.is_ok_and(|m| m.is_dir()) {
        return Err(BAD);
    }
    Ok(())
}

pub(super) async fn open(data: &Path, key: &str) -> Work<PathBuf> {
    let parent = fs::canonicalize(data)
        .await
        .map_err(|_| BAD)?
        .join("transcription");
    private_dir(&parent).await?;
    let mut entries = fs::read_dir(&parent).await.map_err(|_| BAD)?;
    while let Some(entry) = entries.next_entry().await.map_err(|_| BAD)? {
        let name = entry.file_name();
        if name.len() == 64
            && name.as_encoded_bytes().iter().all(u8::is_ascii_hexdigit)
            && entry.metadata().await.is_ok_and(|m| {
                m.is_dir()
                    && m.modified()
                        .ok()
                        .and_then(|t| t.elapsed().ok())
                        .is_some_and(|age| age > TTL)
            })
        {
            let _ = fs::remove_dir_all(entry.path()).await;
        }
    }
    let dir = parent.join(key);
    private_dir(&dir).await?;
    Ok(dir)
}

fn digest(path: &Path, data: &[u8]) -> blake3::Hash {
    let mut hash = blake3::Hasher::new();
    // Bind the data to the recording and the chunk even after relocation.
    hash.update(
        path.parent()
            .unwrap()
            .file_name()
            .unwrap()
            .as_encoded_bytes(),
    )
    .update(path.file_name().unwrap().as_encoded_bytes())
    .update(data)
    .finalize()
}

pub(super) async fn read(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = providers::local(path).await.ok()?;
    let (checksum, data) = bytes.split_at_checked(32)?;
    if digest(path, data).as_bytes() != checksum {
        return None;
    }
    bytes.drain(..32);
    Some(bytes)
}

pub(super) async fn save(path: PathBuf, data: Vec<u8>) -> Work<()> {
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        let dir = path.parent().unwrap();
        let mut tmp = NamedTempFile::new_in(dir)?;
        tmp.write_all(digest(&path, &data).as_bytes())?;
        tmp.write_all(&data)?;
        tmp.as_file().sync_all()?;
        tmp.persist(&path)?;
        std::fs::File::open(dir)?.sync_all()
    })
    .await
    .map_err(|_| BAD)?
    .map_err(|_| BAD)
}
