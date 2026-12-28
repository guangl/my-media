//! Local candidates are never published directly. The consumer must still
//! check the work ID, language, edition, file identity and job lease.
use crate::infrastructure::db;
use std::{path::PathBuf, time::Duration};
use tokio::{fs, io::AsyncWriteExt};

const TTL: Duration = Duration::from_secs(24 * 3600);
fn root() -> PathBuf {
    db::data().join("subscription-candidates")
}
fn path(key: &str) -> PathBuf {
    root().join(blake3::hash(key.as_bytes()).to_hex().as_str())
}

pub(crate) async fn read(key: &str, limit: usize) -> Option<Vec<u8>> {
    if !super::enabled() {
        return None;
    }
    let p = path(key);
    let stat = fs::symlink_metadata(&p).await.ok()?;
    if !stat.is_file() || stat.len() > limit as u64 || stat.modified().ok()?.elapsed().ok()? > TTL {
        return None;
    }
    let bytes = fs::read(p).await.ok()?;
    (bytes.len() <= limit).then_some(bytes)
}

pub(crate) async fn store(key: &str, bytes: &[u8]) -> std::io::Result<()> {
    let dir = root();
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .await?;
    let p = path(key);
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = p.with_extension(format!(
        "{}-{}",
        chrono::Utc::now().timestamp_micros(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)
        .await?;
    f.write_all(bytes).await?;
    f.flush().await?;
    fs::rename(tmp, p).await
}

pub(crate) async fn clean() {
    let Ok(mut dir) = fs::read_dir(root()).await else {
        return;
    };
    let mut entries = vec![];
    let mut total = 0;
    while let Ok(Some(entry)) = dir.next_entry().await {
        if let Ok(stat) = entry.metadata().await
            && stat.is_file()
            && let Ok(time) = stat.modified()
        {
            entries.push((time, stat.len(), entry.path()));
            total += stat.len();
        }
    }
    entries.sort_unstable();
    for (time, size, p) in entries {
        if total <= 512 * 1024 * 1024 && time.elapsed().is_ok_and(|age| age < TTL) {
            break;
        }
        if fs::remove_file(p).await.is_ok() {
            total -= size
        }
    }
}
