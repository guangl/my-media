//! Retire only the redundant import of an archived, successfully retimed SRT.
use super::imports::{archive_dir, import_name, publish};
use crate::{
    infrastructure::resources,
    ingestion::files,
    media::{
        captions::{self, TimingProof, read_regular},
        same, version,
    },
};
use media_format_core::Subtitle;
use std::{fs, path::Path};

// Publication may finish before the scanner can move a newly arrived source.
// In that case the next import verifies the same proof and skips the duplicate.
pub(crate) async fn retire_timing_import(
    file_id: &str,
    video: &str,
    fingerprint: &str,
    locale: &str,
    source: &str,
    digest: &str,
) {
    let Some(proof) = TimingProof::new(locale, source, digest) else {
        return;
    };
    let (id, video, fingerprint, locale) = (
        file_id.to_owned(),
        video.to_owned(),
        fingerprint.to_owned(),
        locale.to_owned(),
    );
    let _ = tokio::task::spawn_blocking(move || {
        retire(&id, &video, &fingerprint, &locale, &proof);
    })
    .await;
}

pub(super) fn retire(
    id: &str,
    video: &str,
    fingerprint: &str,
    locale: &str,
    proof: &TimingProof,
) -> bool {
    let Some(active) = captions::active_dir(id) else {
        return false;
    };
    let Ok(archive) = archive_dir(id, false) else {
        return false;
    };
    retire_verified(&active, &archive, video, fingerprint, locale, proof).is_some()
}

pub(super) fn retire_verified(
    active: &Path,
    archive: &Path,
    video: &str,
    fingerprint: &str,
    locale: &str,
    proof: &TimingProof,
) -> Option<()> {
    if !same(video, fingerprint) || resources::in_use(Path::new(video)) {
        return None;
    }
    proof.verified(active)?;
    let mut budget = 32 << 20;
    for file in fs::read_dir(archive).ok()?.take(64).flatten() {
        let path = file.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if Subtitle::path(&path) != Some(Subtitle::SubRip) || captions::managed_tag(name).is_some()
        {
            continue;
        }
        let source = path.symlink_metadata().ok()?;
        if !source.is_file() || !(1..=8 << 20).contains(&source.len()) {
            continue;
        }
        if source.len() > budget {
            return None;
        }
        budget -= source.len();
        let bytes = read_regular(&path, &source).ok()?;
        if !proof.matches_source(&bytes) {
            continue;
        }
        // Reconstruct the exact output, including Chinese script conversion
        // and the accessibility marker. A matching filename is insufficient.
        let text = std::str::from_utf8(&bytes).ok()?;
        let converted = captions::localized(text, false, locale);
        let stem = Path::new(video).file_stem()?.to_str()?;
        let label = name.strip_prefix(stem).unwrap_or(name);
        let filename = import_name(
            converted.as_bytes(),
            locale,
            captions::hearing_impaired(label),
            "srt",
        );
        let imported = active.join(&filename);
        let meta = imported.symlink_metadata().ok()?;
        if meta.len() != converted.len() as u64
            || read_regular(&imported, &meta).ok()? != converted.as_bytes()
        {
            return None;
        }
        publish(&archive.join(filename), converted.as_bytes()).ok()?;
        proof.verified(active)?;
        if !same(video, fingerprint)
            || resources::in_use(Path::new(video))
            || version(&path.symlink_metadata().ok()?) != version(&source)
        {
            return None;
        }
        return files::retire_caption(&imported, &meta).ok();
    }
    None
}
