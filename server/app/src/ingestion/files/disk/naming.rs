use super::super::Item;
use super::{changed, failed};
use crate::infrastructure::db::{Result, invalid};
use media_organizer_core::{identify::identify, naming};
use metadata_providers::av::filename::{preserved, private_flat_stem, private_organized_stem};

use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) fn component(value: &str) -> Result<&str> {
    naming::component(value).map_err(invalid)
}

pub(crate) fn validate_template(naming: &str) -> Result<()> {
    naming::validate_template(naming).map_err(invalid)
}

// The scanner preserves an existing series across a move. Recognize both
// watermark removal and its undo, using the same title parser as the scanner.
pub(in crate::ingestion::files) fn watermark_titles(
    old: &Path,
    new: &Path,
) -> Option<(String, String)> {
    let from = old.file_stem()?.to_str()?;
    let to = new.file_stem()?.to_str()?;
    let cleans = |a: &str, b: &str| {
        a.contains('@') && (private_flat_stem(a) == b || private_organized_stem(a) == b)
    };
    if from == to || !(cleans(from, to) || cleans(to, from)) {
        return None;
    }
    Some((
        identify(old, old.parent()?, "movie").0,
        identify(new, new.parent()?, "movie").0,
    ))
}

pub(in crate::ingestion::files) fn destination(
    item: &Item,
    dir: &Path,
    intake: bool,
) -> Result<PathBuf> {
    let release = release(item, intake)?;
    let relative = naming::library_destination(release, intake, item.preserve_stem, |incoming| {
        preserved(&item.path, incoming)
    })
    .map_err(invalid)?;
    Ok(dir.join(relative))
}

pub(in crate::ingestion::files) fn release(
    item: &Item,
    intake: bool,
) -> Result<naming::Release<'_>> {
    let tmdb_id = if naming::needs_hint(&item.naming, intake, &item.episode) {
        crate::metadata::tmdb_hint(
            item.path.to_str().ok_or_else(changed)?,
            item.root.to_str().ok_or_else(changed)?,
        )
    } else {
        None
    };
    Ok(naming::Release {
        original: item
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(changed)?,
        parent: item
            .path
            .strip_prefix(&item.root)
            .ok()
            .and_then(Path::parent),
        title: &item.title,
        year: &item.year,
        season: &item.season,
        episode: &item.episode,
        quality: &item.quality,
        naming: &item.naming,
        tmdb_id,
    })
}

// Only reuse a unique real directory. Never descend into a symlink during discovery.
fn existing_dir(parent: &Path, default: &str, matches: impl Fn(&str) -> bool) -> Result<PathBuf> {
    let mut found = Vec::new();
    if parent.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        for entry in fs::read_dir(parent).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !matches(name) {
                continue;
            }
            found.push((name.to_owned(), entry.file_type().map_err(failed)?.is_dir()));
        }
    }
    Ok(parent.join(naming::directory(default, &found).map_err(invalid)?))
}

pub(super) fn episode_destination(
    item: &Item,
    root: &Path,
    season: u32,
    original: &str,
) -> Result<PathBuf> {
    let title = component(&item.title)?;
    let policy = naming::Season {
        title,
        year: &item.year,
        number: season,
    };
    // Provider hints, compatibility punctuation and years belong to the
    // release, not to the localized work directory.
    if item.metadata_title {
        return policy.episode_path(root, &item.episode).map_err(invalid);
    }
    let stem = component(original)?;
    if let Some(dir) = policy.existing(&item.path, root) {
        return Ok(dir.join(stem));
    }
    let show = existing_dir(root, title, |s| policy.matches_title(s))?;
    Ok(existing_dir(&show, &policy.default_name(), |s| policy.matches_season(s))?.join(stem))
}
