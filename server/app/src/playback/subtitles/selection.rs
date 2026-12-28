use crate::media::captions;
use base64::{Engine, engine::general_purpose::STANDARD};
use media_format_core::Subtitle;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use subtitle_core::language;

fn rank(label: &str, locale: &str, prefer_traditional: Option<bool>, hearing: bool) -> Option<u8> {
    if !language::matches(label, locale) || captions::partial(label) {
        return None;
    }
    let label = label.to_ascii_lowercase();
    if ["commentary", "解说", "解說", "注释", "註釋"]
        .iter()
        .any(|tag| label.contains(tag))
    {
        return None;
    }
    // SDH can carry the entire dialogue. Prefer regular tracks when present.
    let priority = if hearing || captions::hearing_impaired(&label) {
        3
    } else {
        0
    };
    let Some(prefer_traditional) = prefer_traditional else {
        return Some(priority);
    };
    let mut words = label.split(|c: char| !c.is_alphanumeric());
    let traditional = if label.contains(['简', '簡'])
        || words
            .clone()
            .any(|s| matches!(s, "chs" | "hans" | "cn" | "sc" | "gb"))
    {
        false
    } else if label.contains('繁')
        || words.any(|s| matches!(s, "cht" | "hant" | "tw" | "hk" | "mo" | "tc" | "big5"))
    {
        true
    } else {
        return Some(priority + 1);
    };
    Some(
        priority
            + if prefer_traditional == traditional {
                0
            } else {
                2
            },
    )
}

enum Track<'a> {
    External(&'a str),
    Embedded(usize),
}

fn external_key(name: &str) -> String {
    format!(
        "external-0-{}",
        STANDARD.encode(Sha256::digest(name.as_bytes()))
    )
}

#[derive(Default)]
pub(in crate::playback) struct Preferences {
    timed: Option<String>,
    fallback: Option<PathBuf>,
    excluded: Vec<PathBuf>,
}

impl Preferences {
    pub(in crate::playback) fn choose(
        self,
        mode: &str,
        locale: &str,
        video: &str,
        files: &[PathBuf],
        streams: &[Value],
    ) -> String {
        if let Some(key) = self.timed {
            return key;
        }
        if self.excluded.is_empty() && self.fallback.is_none() {
            return automatic(mode, locale, video, files, streams);
        }
        // Filter only the automatic choice. The original paths and ordinals
        // remain available in the session for explicit user selection.
        let mut eligible: Vec<_> = files
            .iter()
            .filter(|file| !self.excluded.contains(file))
            .cloned()
            .collect();
        if let Some(copy) = self.fallback {
            // A newly supplied full track wins ties with the fallback.
            eligible.sort_by_key(|file| *file == copy);
        }
        automatic(mode, locale, video, &eligible, streams)
    }
}

pub(in crate::playback) async fn preferences(
    mode: &str,
    locale: &str,
    generated: &Value,
    sidecars: &[PathBuf],
    managed: impl FnOnce() -> Option<PathBuf> + Send + 'static,
) -> Preferences {
    if mode != "zh" || sidecars.is_empty() {
        return Preferences::default();
    }
    let Some(rejected) = generated["rejectedSources"]
        .as_object()
        .filter(|s| !s.is_empty())
    else {
        return Preferences {
            timed: timed(mode, locale, generated, sidecars, managed).await,
            ..Default::default()
        };
    };
    let tag = language::tag(generated["tag"].as_str().unwrap_or_default());
    if tag.is_empty() || generated["tag"] != tag {
        return Preferences::default();
    }
    let matches = language::tag(locale) == tag;
    let output = generated["digest"]
        .as_str()
        .and_then(|s| blake3::Hash::from_hex(s).ok());
    let candidates: Vec<_> = sidecars
        .iter()
        .filter_map(|file| {
            let digest = rejected.get(&captions::sidecar_key(file))?.as_str()?;
            Some((file.clone(), blake3::Hash::from_hex(digest).ok()?))
        })
        .collect();
    tokio::task::spawn_blocking(move || {
        let mut preferences = Preferences::default();
        let mut edited = false;
        for (file, original) in candidates {
            // Changing script preferences cannot repair a rejected timeline.
            // A manually corrected file, on the other hand, is a new source.
            match captions::sidecar_digest(&file) {
                Some(current) if current != original => edited = true,
                _ => preferences.excluded.push(file),
            }
        }
        if let Some(dir) = managed() {
            let copy = dir.join(format!("mymedia.{tag}.srt"));
            if !matches || edited || output.is_none() || captions::sidecar_digest(&copy) != output {
                preferences.excluded.push(copy);
            } else {
                preferences.fallback = Some(copy);
            }
        }
        preferences
    })
    .await
    .unwrap_or_default()
}

// Only elevate the generated copy linked to this file and this language.
// The list and ordinals stay intact for users choosing a different track.
pub(in crate::playback) async fn timed(
    mode: &str,
    locale: &str,
    generated: &Value,
    sidecars: &[PathBuf],
    managed: impl FnOnce() -> Option<PathBuf> + Send + 'static,
) -> Option<String> {
    if mode != "zh" || sidecars.is_empty() {
        return None;
    }
    let proof = captions::TimingProof::recorded(locale, generated)?;
    let path = tokio::task::spawn_blocking(move || proof.verified(&managed()?))
        .await
        .ok()??;
    if !sidecars.contains(&path) {
        return None;
    }
    Some(external_key(path.file_name()?.to_str()?))
}

pub(in crate::playback) fn automatic(
    mode: &str,
    locale: &str,
    video: &str,
    sidecars: &[PathBuf],
    streams: &[Value],
) -> String {
    // "zh" is the existing wire value for automatic selection. The library
    // decides the target language for both streaming and new offline copies.
    let target = language::tag(locale);
    if mode != "zh" || target.is_empty() {
        return "no".into();
    }
    let script = language::chinese(target).then(|| language::traditional(target));
    let path = Path::new(video);
    let external = sidecars.iter().filter_map(|file| {
        let name = file.file_name()?.to_str()?;
        // A movie title such as "It" is not a language tag. Only sibling
        // files carry the video stem, managed files have independent names.
        let label = if file.parent() == path.parent() || file.parent().is_some_and(captions::folder)
        {
            name.strip_prefix(path.file_stem()?.to_str()?)?
                .strip_prefix('.')?
        } else {
            name
        };
        Some((rank(label, target, script, false)?, Track::External(name)))
    });
    let embedded = streams
        .iter()
        .filter(|s| s["codec_type"] == "subtitle")
        .enumerate()
        .filter_map(|(i, s)| {
            if s["disposition"]["comment"] == 1
                || s["disposition"]["forced"] == 1
                || s["codec_name"].as_str().and_then(Subtitle::codec).is_none()
            {
                return None;
            }
            let tags = &s["tags"];
            let label = format!(
                "{} {}",
                tags["language"].as_str().unwrap_or_default(),
                tags["title"].as_str().unwrap_or_default()
            );
            let hearing = s["disposition"]["hearing_impaired"] == 1;
            Some((
                rank(&label, target, script, hearing)?,
                Track::Embedded(i + 1),
            ))
        });
    match external.chain(embedded).min_by_key(|entry| entry.0) {
        // Match SessionInfo.sidecarKey. Identical files tie, so the first occurrence wins.
        Some((_, Track::External(name))) => external_key(name),
        Some((_, Track::Embedded(number))) => number.to_string(),
        None => "no".into(),
    }
}
