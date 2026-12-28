//! Shared file identity and extension rules for ingestion and playback.
use media_format_core as formats;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

pub(crate) mod bandwidth;
pub(crate) mod captions;
pub(crate) mod discs;
pub(crate) mod files;
pub(crate) mod hls;
pub(crate) mod language;
pub(crate) mod probe;
pub(crate) mod range;
pub(crate) mod sidecars;
pub(crate) mod subtitle_text;

#[cfg(test)]
mod tests;

pub(crate) fn version(m: &std::fs::Metadata) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}:{}",
        m.dev(),
        m.ino(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec()
    )
}

pub(crate) fn video_extension(ext: &str) -> bool {
    formats::Container::extension(ext) != formats::Container::Unknown
}

fn file_version(path: &Path, m: &std::fs::Metadata) -> String {
    let mut fp = version(m);
    if path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| formats::audio::music(&e.to_ascii_lowercase()))
    {
        for ext in ["cue", "CUE"] {
            if let Ok(meta) = path.with_extension(ext).symlink_metadata()
                && meta.is_file()
            {
                fp.push_str(&format!(":{ext}:{}", version(&meta)));
                break;
            }
        }
    }
    fp
}

pub(crate) fn same(path: &str, fp: &str) -> bool {
    let Some((version, _)) = fp.rsplit_once(':') else {
        return false;
    };
    matches_version(Path::new(path), version)
}

fn matches_version(path: &Path, expected: &str) -> bool {
    let expected = expected
        .split_once(":hls:")
        .map_or(expected, |(base, _)| base);
    path.symlink_metadata()
        .is_ok_and(|m| m.is_file() && file_version(path, &m) == expected)
        && path.canonicalize().is_ok_and(|v| v == path)
}
