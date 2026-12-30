//! Local candidates are never published directly. The consumer must still
//! check the work ID, language, edition, file identity and job lease.
use crate::infrastructure::db;
use rustix::fs::{AtFlags, Dir, Mode, OFlags, open, openat, renameat, unlinkat};
use std::{
    fs::{DirBuilder, File},
    io::{self, Read, Write},
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    time::Duration,
};
use tokio::task::spawn_blocking;
use uuid::Uuid;

#[cfg(test)]
#[path = "../../../../tests/app/library/prefetch/cache/tests.rs"]
mod tests;

const TTL: Duration = Duration::from_secs(24 * 3600);
fn root() -> PathBuf {
    db::data().join("subscription-candidates")
}

fn name(key: &str) -> String {
    blake3::hash(key.as_bytes()).to_hex().to_string()
}

// Anchor every operation to the same directory even if its path is replaced.
fn directory() -> io::Result<File> {
    Ok(open(
        root(),
        OFlags::DIRECTORY | OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?
    .into())
}

fn candidate(dir: &File, name: &str) -> Option<(File, std::fs::Metadata)> {
    let file = File::from(
        openat(
            dir,
            name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .ok()?,
    );
    let stat = file.metadata().ok()?;
    stat.is_file().then_some((file, stat))
}

pub(crate) async fn read(key: &str, limit: usize) -> Option<Vec<u8>> {
    if !super::enabled() {
        return None;
    }
    let name = name(key);
    spawn_blocking(move || {
        let (file, stat) = candidate(&directory().ok()?, &name)?;
        if stat.len() > limit as u64 || stat.modified().ok()?.elapsed().ok()? > TTL {
            return None;
        }
        let mut bytes = Vec::new();
        file.take((limit as u64).saturating_add(1))
            .read_to_end(&mut bytes)
            .ok()?;
        (bytes.len() <= limit).then_some(bytes)
    })
    .await
    .ok()
    .flatten()
}

pub(crate) async fn store(key: &str, bytes: &[u8]) -> io::Result<()> {
    let name = name(key);
    let bytes = bytes.to_vec();
    spawn_blocking(move || {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(root())?;
        let dir = directory()?;
        let tmp = format!("{name}.{}", Uuid::new_v4());
        let mut f = File::from(openat(
            &dir,
            tmp.as_str(),
            OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )?);
        let result = f.write_all(&bytes).and_then(|()| {
            renameat(&dir, tmp.as_str(), &dir, name.as_str()).map_err(io::Error::from)
        });
        if result.is_err() {
            let _ = unlinkat(&dir, tmp.as_str(), AtFlags::empty());
        }
        result
    })
    .await?
}

fn temporary(suffix: &str) -> bool {
    // Older writers used a timestamp and a process-local counter.
    Uuid::try_parse(suffix).is_ok()
        || suffix
            .split_once('-')
            .is_some_and(|(stamp, seq)| stamp.parse::<i64>().is_ok() && seq.parse::<u64>().is_ok())
}

pub(crate) async fn clean() {
    let _ = spawn_blocking(|| {
        let dir = directory()?;
        let mut entries = vec![];
        let mut total = 0u64;
        for entry in Dir::read_from(&dir)? {
            let entry = entry?;
            if let Ok(name) = entry.file_name().to_str()
                && let Some(digest) = name.get(..64)
                && digest.bytes().all(|b| b.is_ascii_hexdigit())
                && (name.len() == 64 || name[64..].strip_prefix('.').is_some_and(temporary))
                && let Some((_, stat)) = candidate(&dir, name)
                && let Ok(time) = stat.modified()
            {
                if name.len() != 64 && time.elapsed().is_ok_and(|age| age < TTL) {
                    continue;
                }
                entries.push((time, stat.len(), name.to_owned()));
                total = total.saturating_add(stat.len());
            }
        }
        entries.sort_unstable();
        for (time, size, name) in entries {
            if total <= 512 * 1024 * 1024 && time.elapsed().is_ok_and(|age| age < TTL) {
                break;
            }
            if unlinkat(&dir, name.as_str(), AtFlags::empty()).is_ok() {
                total = total.saturating_sub(size);
            }
        }
        Ok::<_, io::Error>(())
    })
    .await;
}
