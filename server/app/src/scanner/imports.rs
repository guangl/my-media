use super::{Lease, timing};
use crate::media::{
    captions::{self, TimingProof, read_regular},
    language, same, subtitle_text,
};
use crate::{
    db::TextRow,
    db::{self, Result, invalid, offline},
    files, resources, services,
};
use diesel::{
    sql_query,
    sql_types::{Array, Text},
};
use diesel_async::RunQueryDsl;
use media_format_core::Subtitle;
use serde::Deserialize;
use serde_json::Value;
use subtitle_core::{parse, timing::within};

use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

fn conflict() -> connectrpc::ConnectError {
    invalid("字幕源或目标已变化，保留原文件")
}
pub(super) fn publish(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or_else(conflict)?;
    if parent.canonicalize().map_err(offline)? != parent {
        return Err(conflict());
    }
    if path.symlink_metadata().is_err() {
        let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(offline)?;
        tmp.write_all(bytes).map_err(offline)?;
        tmp.as_file().sync_all().map_err(offline)?;
        tmp.persist_noclobber(path).map_err(offline)?;
        fs::File::open(parent)
            .and_then(|dir| dir.sync_all())
            .map_err(offline)?;
    }
    let meta = path.symlink_metadata().map_err(offline)?;
    if meta.len() != bytes.len() as u64 || read_regular(path, &meta).map_err(offline)? != bytes {
        return Err(conflict());
    }
    Ok(())
}
pub(super) fn archive_dir(id: &str, create: bool) -> Result<PathBuf> {
    let base = db::data().canonicalize().map_err(offline)?;
    let archive = captions::directory(base.join("shared"), create)
        .and_then(|p| captions::directory(p.join("subtitles"), create))
        .and_then(|p| captions::directory(p.join("original"), create))
        .and_then(|p| captions::managed_dir(&p, id, create))
        .ok_or_else(conflict)?;
    Ok(archive)
}

fn bitmap_matches(label: &str, locale: &str) -> bool {
    let label = label.to_ascii_lowercase();
    let tag = label.trim_end_matches(".sup");
    if language::traditional(locale) {
        [
            "zh-tw", "zh-hk", "zh-hant", "cht", "tc", "繁体", "繁體", "繁中",
        ]
        .contains(&tag)
    } else if language::chinese(locale) {
        ["zh-cn", "zh-hans", "chs", "sc", "简体", "简中"].contains(&tag)
    } else {
        language::matches(label.as_str(), locale)
    }
}

// None means leave the source untouched. Only a reliable, timed foreign track
// may go into the original archive without also publishing an active copy.
fn checked_subrip(bytes: &[u8], duration: f64, locale: &str, labelled: bool) -> Option<bool> {
    let cues = parse(bytes).ok()?;
    if !within(&cues, duration, 0) {
        return None;
    }
    if labelled {
        return subtitle_text::dialogue(&cues, locale, true).then_some(true);
    }
    let source = subtitle_text::detected(&cues)?;
    Some(language::matches(source, locale))
}

// The scheduler sees the inventory before import runs. A matching suffix alone
// must not suppress filling a missing or out-of-range SubRip file.
pub(super) async fn confirm(
    inventory: &mut HashMap<String, captions::Inventory>,
    video: &str,
    embedded: bool,
    duration: f64,
    locale: &str,
    timing: bool,
) -> Result<Option<String>> {
    if embedded {
        inventory.entry(video.to_owned()).or_default().target = true;
        return Ok(None);
    }
    let Some(labels) = inventory.get_mut(video) else {
        return Ok(None);
    };
    if labels.target || labels.pending.is_empty() {
        return Ok(None);
    }
    let pending = std::mem::take(&mut labels.pending);
    let tag = language::tag(locale);
    let (target, source) = tokio::task::spawn_blocking(move || {
        // Never guess which of several editions or cuts should be retimed.
        let unique = timing && pending.len() == 1;
        for track in pending {
            let path = &track.path;
            if let Ok(meta) = path.symlink_metadata()
                && (1..=8 << 20).contains(&meta.len())
                && let Ok(bytes) = read_regular(path, &meta)
                && checked_subrip(&bytes, duration, tag, track.labelled) == Some(true)
            {
                let source = (unique && track.unique_video)
                    .then(|| blake3::hash(&bytes).to_hex().to_string());
                return (true, source);
            }
        }
        (false, None)
    })
    .await
    .map_err(offline)?;
    labels.target = target;
    Ok(source)
}

pub(super) fn import_name(output: &[u8], locale: &str, hearing: bool, ext: &str) -> String {
    let tag = match language::tag(locale) {
        "zh" => "zh-Hans",
        tag => tag,
    };
    let digest = blake3::hash(output).to_hex();
    let variant = if hearing { ".sdh" } else { "" };
    format!("import-{}{variant}.{tag}.{ext}", &digest[..16])
}

// A whole-library rescan cannot make a recently written sidecar stable
// sooner. Keep the normal five-second minimum for changes near the deadline.
pub(super) fn stability_delay(age: u64) -> Option<i32> {
    let remaining = 45_u64.saturating_sub(age);
    (remaining > 0).then_some(remaining.max(5) as i32)
}

fn import(item: &Item, path: &Path, suffix: &str) -> Result<Option<i32>> {
    let (video, fp, id, locale) = (
        item.path.as_str(),
        item.fingerprint.as_str(),
        item.id.as_str(),
        item.language.as_str(),
    );
    if language::tag(locale).is_empty() {
        return Ok(None);
    }
    let meta = path.symlink_metadata().map_err(offline)?;
    if !meta.is_file()
        || path.canonicalize().map_err(offline)? != path
        || !same(video, fp)
        || resources::in_use(Path::new(video))
    {
        return Ok(None);
    }
    if let Ok(age) = meta.modified().map_err(offline)?.elapsed()
        && let Some(delay) = stability_delay(age.as_secs())
    {
        return Ok(Some(delay));
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .ok_or_else(conflict)?
        .to_ascii_lowercase();
    let Some(format) = Subtitle::path(path).filter(|s| s.text() || *s == Subtitle::Pgs) else {
        return Ok(None);
    };
    let limit = if format.large() { 128 << 20 } else { 8 << 20 };
    if !(1..=limit).contains(&meta.len()) {
        return Ok(None);
    }
    let bytes = read_regular(path, &meta).map_err(offline)?;
    let unknown = captions::chinese(suffix) == "unknown";
    let mut selected = language::matches(suffix, locale);
    if format == Subtitle::SubRip && (unknown || selected) {
        // Leave invalid or ambiguous files in place. Reserving their archive
        // name would prevent importing a corrected copy on the next scan.
        let Some(matched) = checked_subrip(&bytes, item.duration, locale, !unknown) else {
            if !unknown {
                tracing::warn!(file_id=%id, "invalid subtitle preserved without activation");
            }
            return Ok(None);
        };
        selected = matched;
    } else if unknown {
        let Ok(text) = std::str::from_utf8(&bytes) else {
            return Ok(None);
        };
        if format == Subtitle::Pgs
            || text.chars().any(|ch| ('ぁ'..='ヿ').contains(&ch))
            || text
                .chars()
                .filter(|ch| ('一'..='鿿').contains(ch))
                .take(20)
                .count()
                < 20
        {
            return Ok(None);
        }
        selected = language::chinese(locale);
    }
    let name = path.file_name().ok_or_else(conflict)?;
    publish(&archive_dir(id, true)?.join(name), &bytes)?;
    if selected {
        let dir = captions::managed_root(true)
            .and_then(|p| captions::managed_dir(&p, id, true))
            .ok_or_else(conflict)?;
        if format == Subtitle::Pgs {
            // Bitmap tracks cannot be converted between Chinese scripts.
            if !bitmap_matches(suffix, locale) {
                return Ok(None);
            }
            publish(&dir.join(name), &bytes)?;
        } else {
            // A matching retimed file may already exist if the sidecar
            // was too fresh to import during the initial scan.
            let corrected = format == Subtitle::SubRip
                && TimingProof::recorded(locale, &item.generated).is_some_and(|proof| {
                    proof.matches_source(&bytes) && proof.verified(&dir).is_some()
                });
            if !corrected {
                let output = if language::chinese(locale) {
                    let text = std::str::from_utf8(&bytes).map_err(offline)?;
                    if !text.chars().any(|ch| ('一'..='鿿').contains(&ch)) {
                        return Ok(None);
                    }
                    captions::localized(text, format == Subtitle::Styled, locale).into_bytes()
                } else {
                    bytes
                };
                let filename =
                    import_name(&output, locale, captions::hearing_impaired(suffix), &ext);
                publish(&dir.join(filename), &output)?;
            }
        }
    }
    if !same(video, fp) {
        return Err(conflict());
    }
    files::retire_caption(path, &meta)?;
    Ok(None)
}

#[derive(Deserialize)]
struct Item {
    path: String,
    fingerprint: String,
    id: String,
    language: String,
    replacement: bool,
    generated: Value,
    duration: f64,
}

pub(super) fn owned(
    name: &str,
    bytes: &[u8],
    locale: &str,
    replacement: bool,
    generated: &Value,
) -> bool {
    let Some(tag) = captions::managed_tag(name) else {
        return false;
    };
    if language::tag(tag) == language::tag(locale) || language::tag(locale).is_empty() {
        return false;
    }
    let hash = blake3::hash(bytes).to_hex();
    if name.starts_with("mymedia.") {
        // The publisher handles language changes that still need a translation.
        return replacement && generated["tag"] == tag && generated["digest"] == hash.as_str();
    }
    name.strip_prefix("import-")
        .is_some_and(|tail| tail.starts_with(&hash[..16]))
}

fn archive_previous(item: &Item, path: &Path) -> Result<bool> {
    let dir = captions::managed_root(false)
        .and_then(|root| captions::managed_dir(&root, &item.id, false))
        .ok_or_else(conflict)?;
    if path.parent() != Some(dir.as_path())
        || path.canonicalize().map_err(offline)? != path
        || !captions::supported(path)
    {
        return Ok(false);
    }
    let meta = path.symlink_metadata().map_err(offline)?;
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return Ok(false);
    };
    if !meta.is_file() || !(1..=8 << 20).contains(&meta.len()) {
        return Ok(false);
    }
    let bytes = read_regular(path, &meta).map_err(offline)?;
    if bytes.len() as u64 != meta.len()
        || !owned(
            name,
            &bytes,
            &item.language,
            item.replacement,
            &item.generated,
        )
    {
        return Ok(false);
    }
    publish(&archive_dir(&item.id, true)?.join(name), &bytes)?;
    if !same(&item.path, &item.fingerprint) || resources::in_use(Path::new(&item.path)) {
        return Ok(false);
    }
    files::retire_caption(path, &meta)?;
    Ok(true)
}

pub(super) async fn collect(
    pool: &db::Db,
    l: &Lease,
    root: &str,
    entries: Vec<(String, PathBuf, String)>,
    obsolete: HashMap<String, Vec<PathBuf>>,
) -> Result<Option<i32>> {
    if entries.is_empty() && obsolete.is_empty() {
        return Ok(None);
    }
    let protected = services::torrents(pool, "all").await?;
    let paths: Vec<_> = entries
        .iter()
        .map(|e| &e.0)
        .chain(obsolete.keys())
        .collect();
    let rows = sql_query(
        "SELECT json_build_object('path',c.path,'fingerprint',c.fingerprint,'id',f.id,'language',l.language,
     'replacement',coalesce(c.media_info->>'subtitleTarget'=l.language,false),
     'generated',c.media_info->'generatedSubtitle','duration',coalesce((c.media_info->>'duration')::float8,0))::text data FROM mymedia.catalog c
 JOIN mymedia.library l ON l.id=c.library_id JOIN mymedia.edition e ON e.media_id=c.id
 JOIN mymedia.media_file f ON f.edition_id=e.id AND f.path=c.path
 JOIN mymedia.scan s ON s.library_id=l.id
 WHERE s.id=$1::uuid AND s.lease=$2::uuid AND s.status='running' AND s.expires>now()
 AND c.root=$3 AND c.path=ANY($4) AND c.root=ANY(l.roots) AND NOT c.root=ANY(l.unavailable)
 AND NOT l.retired AND NOT c.removed AND NOT c.held AND c.missing_since IS NULL AND c.problem=''",
    )
    .bind::<Text, _>(&l.id)
    .bind::<Text, _>(&l.token)
    .bind::<Text, _>(root)
    .bind::<Array<Text>, _>(paths)
    .load::<TextRow>(&mut db::connection(pool).await?)
    .await
    .map_err(offline)?;
    let mut known = HashMap::new();
    for row in rows {
        let item: Item = serde_json::from_str(&row.data).map_err(offline)?;
        known.insert(item.path.clone(), item);
    }
    tokio::task::spawn_blocking(move || {
        let mut retry = None;
        for (video, path, suffix) in entries {
            let Some(item) = known.get(&video) else {
                continue;
            };
            if protected
                .iter()
                .any(|p| path.starts_with(p) || Path::new(&video).starts_with(p))
            {
                continue;
            }
            match import(item, &path, &suffix) {
                Ok(delay) => retry = retry.into_iter().chain(delay).min(),
                Err(_) => {
                    tracing::warn!(file_id=%item.id,"subtitle import failed, source retained")
                }
            }
        }
        for (video, paths) in obsolete {
            let Some(item) = known.get(&video) else {
                continue;
            };
            if !same(&video, &item.fingerprint)
                || resources::in_use(Path::new(&video))
                || protected.iter().any(|p| Path::new(&video).starts_with(p))
            {
                continue;
            }
            if let Some(proof) = TimingProof::recorded(&item.language, &item.generated)
                && timing::retire(&item.id, &video, &item.fingerprint, &item.language, &proof)
            {
                retry = Some(5);
            }
            for path in paths {
                match archive_previous(item, &path) {
                    Ok(true) => retry = Some(5),
                    Ok(false) => {}
                    Err(_) => tracing::warn!(file_id=%item.id, "previous subtitle retained"),
                }
            }
        }
        retry
    })
    .await
    .map_err(offline)
}
