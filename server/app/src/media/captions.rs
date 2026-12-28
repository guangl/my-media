use super::{files::File, version};
use crate::infrastructure::db::{self, uuid};
use media_format_core::Subtitle;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
pub(crate) use subtitle_core::captions::{
    Inventory, belongs_to_sibling, chinese, embedded, folder, foreign_track, hearing_impaired,
    localized, managed_tag, partial, review_frames,
};
use subtitle_core::{
    captions::{self, ManagedTracks, SidecarKind},
    language,
};

pub(crate) fn supported(path: &Path) -> bool {
    Subtitle::path(path).is_some_and(Subtitle::text)
}
// Bitmap tracks are not text translation inputs. An unpaired .sub can also
// be an unrelated file, so never claim it without the matching index.
pub(crate) fn bitmap(path: &Path) -> bool {
    let regular = |p: &Path, max: u64| {
        p.symlink_metadata()
            .is_ok_and(|m| m.is_file() && (1..=max).contains(&m.len()))
    };
    let small = 8 << 20;
    let large = 128 << 20;
    match Subtitle::path(path) {
        Some(Subtitle::Pgs | Subtitle::Matroska) => regular(path, large),
        Some(Subtitle::Index) => {
            regular(path, small)
                && ["sub", "SUB"]
                    .iter()
                    .any(|e| regular(&path.with_extension(e), large))
        }
        Some(Subtitle::Data) => {
            regular(path, large)
                && ["idx", "IDX"]
                    .iter()
                    .any(|e| regular(&path.with_extension(e), small))
        }
        _ => false,
    }
}

pub(crate) fn index(
    files: &[File],
    captions: Vec<PathBuf>,
    imports: &mut Vec<(String, PathBuf, String)>,
    locale: &str,
    check_srt: bool,
) -> HashMap<String, Inventory> {
    captions::index(
        files.iter().map(|file| file.path.as_str()),
        captions,
        imports,
        locale,
        check_srt,
        |path| match Subtitle::path(path) {
            Some(Subtitle::SubRip) => SidecarKind::SubRip,
            Some(format) if format.text() || format == Subtitle::Pgs => SidecarKind::TextOrPgs,
            _ => SidecarKind::Other,
        },
    )
}

// Resolve the configured data root once per operation. Neither sub nor the
// per-file directory may redirect reads or writes outside the data root.
pub(crate) fn managed_root(create: bool) -> Option<PathBuf> {
    let root = db::data().canonicalize().ok()?;
    let shared = directory(root.join("shared"), create)?;
    let subtitles = directory(shared.join("subtitles"), create)?;
    directory(subtitles.join("active"), create)
}

pub(crate) fn directory(path: PathBuf, create: bool) -> Option<PathBuf> {
    if create
        && let Err(error) = fs::create_dir(&path)
        && error.kind() != std::io::ErrorKind::AlreadyExists
    {
        return None;
    }
    path.symlink_metadata().ok()?.is_dir().then_some(path)
}

pub(crate) fn managed_dir(root: &Path, id: &str, create: bool) -> Option<PathBuf> {
    if !uuid(id) {
        return None;
    }
    directory(root.join(id), create)
}

pub(crate) fn active_dir(id: &str) -> Option<PathBuf> {
    managed_dir(&managed_root(false)?, id, false)
}

// A rejected track is local to one media file and one exact sidecar path.
// Keep paths out of catalog metadata, including those in private libraries.
pub(crate) fn sidecar_key(path: &Path) -> String {
    blake3::hash(path.as_os_str().as_encoded_bytes())
        .to_hex()
        .to_string()
}

pub(crate) fn sidecar_digest(path: &Path) -> Option<blake3::Hash> {
    let meta = path.symlink_metadata().ok()?;
    if !(1..=8 << 20).contains(&meta.len()) {
        return None;
    }
    Some(blake3::hash(&read_regular(path, &meta).ok()?))
}

/// Read only the regular file observed by the caller, without following a
/// replaced link or accepting a partial write.
pub(crate) fn read_regular(path: &Path, meta: &fs::Metadata) -> io::Result<Vec<u8>> {
    let changed = || io::Error::other("subtitle file changed");
    if !meta.is_file() || !(1..=128 << 20).contains(&meta.len()) || path.canonicalize()? != path {
        return Err(changed());
    }
    let source = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if version(&source.metadata()?) != version(meta) {
        return Err(changed());
    }
    let mut bytes = Vec::new();
    (&source).take(meta.len() + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != meta.len() || version(&source.metadata()?) != version(meta) {
        return Err(changed());
    }
    Ok(bytes)
}

/// The record links one original SubRip file to a generated, retimed copy.
/// Ordinary translations have no timing source and retain their normal rank.
pub(crate) struct TimingProof {
    tag: &'static str,
    source: blake3::Hash,
    output: blake3::Hash,
}

impl TimingProof {
    pub(crate) fn new(locale: &str, source: &str, output: &str) -> Option<Self> {
        let tag = language::tag(locale);
        if tag.is_empty() || source == output {
            return None;
        }
        let hash = |s: &str| {
            if s.len() != 64 || s.bytes().any(|b| b.is_ascii_uppercase()) {
                return None;
            }
            blake3::Hash::from_hex(s).ok()
        };
        Some(Self {
            tag,
            source: hash(source)?,
            output: hash(output)?,
        })
    }

    pub(crate) fn recorded(locale: &str, generated: &Value) -> Option<Self> {
        let proof = Self::new(
            locale,
            generated["timingSource"].as_str()?,
            generated["digest"].as_str()?,
        )?;
        (generated["tag"] == proof.tag).then_some(proof)
    }

    pub(crate) fn matches_source(&self, bytes: &[u8]) -> bool {
        blake3::hash(bytes) == self.source
    }

    pub(crate) fn verified(&self, dir: &Path) -> Option<PathBuf> {
        let path = dir.join(format!("mymedia.{}.srt", self.tag));
        (sidecar_digest(&path)? == self.output).then_some(path)
    }
}

pub(crate) fn merge_managed(
    status: &mut HashMap<String, Inventory>,
    path: &str,
    dir: &Path,
    locale: &str,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut tracks = ManagedTracks::default();
    for entry in entries.flatten() {
        let file = entry.path();
        let text = supported(&file)
            && file
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && (1..=8 << 20).contains(&m.len()));
        if !text && !bitmap(&file) {
            continue;
        }
        if file.file_name().and_then(|n| n.to_str()).is_some() {
            tracks.observe(
                status.entry(path.to_owned()).or_default(),
                file,
                text,
                locale,
            );
        }
    }
}
