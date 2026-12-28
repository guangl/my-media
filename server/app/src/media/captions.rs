use super::{files::File, language, version};
use crate::db::{self, uuid};
use ferrous_opencc::{OpenCC, config::BuiltinConfig};
use media_format_core::Subtitle;
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub(crate) fn review_frames(duration: f64) -> usize {
    if duration >= 180.0 { 36 } else { 6 }
}

pub(crate) fn simplified(text: &str, ass: bool) -> String {
    static CC: LazyLock<OpenCC> =
        LazyLock::new(|| OpenCC::from_config(BuiltinConfig::T2s).expect("embedded T2S"));
    convert(text, ass, &CC)
}

pub(crate) fn localized(text: &str, ass: bool, locale: &str) -> String {
    if !language::chinese(locale) {
        return text.to_owned();
    }
    if !language::traditional(locale) {
        return simplified(text, ass);
    }
    static TW: LazyLock<OpenCC> =
        LazyLock::new(|| OpenCC::from_config(BuiltinConfig::S2tw).expect("embedded S2TW"));
    static HK: LazyLock<OpenCC> =
        LazyLock::new(|| OpenCC::from_config(BuiltinConfig::S2hk).expect("embedded S2HK"));
    let hk = locale
        .rsplit(['-', '_'])
        .next()
        .is_some_and(|s| s.eq_ignore_ascii_case("hk"));
    convert(text, ass, if hk { &HK } else { &TW })
}

fn convert(text: &str, ass: bool, converter: &OpenCC) -> String {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{[^}]*\}|<[^>]*>").unwrap());
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let mut start = 0;
        if ass {
            let Some((offset, _)) = line.match_indices(',').nth(8).filter(|_| {
                line.get(..9)
                    .is_some_and(|s| s.eq_ignore_ascii_case("Dialogue:"))
            }) else {
                out.push_str(line);
                continue;
            };
            start = offset + 1;
            out.push_str(&line[..start]);
        }
        while let Some(tag) = TAG.find_at(line, start) {
            out.push_str(&converter.convert(&line[start..tag.start()]));
            out.push_str(tag.as_str());
            start = tag.end();
        }
        out.push_str(&converter.convert(&line[start..]));
    }
    out
}

pub(crate) fn folder(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| {
            matches!(
                name.to_ascii_lowercase().as_str(),
                "subs" | "sub" | "subtitles" | "字幕"
            )
        })
}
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
pub(crate) fn belongs_to_sibling(path: &Path, longer: &HashSet<String>) -> bool {
    path.file_name()
        .and_then(|s| s.to_str())
        .is_none_or(|name| {
            name.match_indices(['.', '-'])
                .any(|(i, _)| longer.contains(&name[..i]))
        })
}

// Classify only the suffix after the matching video stem. Chinese takes
// precedence over other languages on bilingual tracks.
pub(crate) fn chinese(name: &str) -> &'static str {
    let name = name.to_ascii_lowercase();
    if language::chinese_label(&name) {
        return "yes";
    }
    // A bare "it" can also be an English title or part of a release name.
    // Only accept Italian in a complete subtitle label, including archived
    // names such as "Film.full.ita.srt".
    let mut other = name.rsplit_once('.').is_some_and(|(tags, _)| {
        let tags = tags.strip_prefix('.').unwrap_or(tags);
        let language = tags.rsplit_once(".full.").map_or(tags, |(_, tag)| tag);
        foreign_track(language)
    });
    for word in name.split(|c: char| !c.is_alphanumeric()) {
        other |= foreign_tag(word);
    }
    if other { "no" } else { "unknown" }
}

pub(crate) fn foreign_track(tags: &str) -> bool {
    let language = tags.strip_prefix("full.").unwrap_or(tags);
    // This is also the allowlist for moving sidecars during file organization.
    // Keep Romanian codes out of the free-text matcher: "Rum" can be a title.
    let code = |tag: &str| foreign_tag(tag) || matches!(tag, "it" | "hi" | "ro" | "ron" | "rum");
    language == "ita"
        || code(language)
        || language
            .split_once(['-', '_'])
            .is_some_and(|(base, region)| {
                region.len() == 2 && region.bytes().all(|b| b.is_ascii_alphabetic()) && code(base)
            })
}

fn foreign_tag(word: &str) -> bool {
    matches!(
        word,
        "en" | "eng"
            | "ja"
            | "jap"
            | "jpn"
            | "ko"
            | "kor"
            | "fr"
            | "fra"
            | "fre"
            | "de"
            | "deu"
            | "ger"
            | "es"
            | "spa"
            | "ru"
            | "rus"
            | "jp"
            | "pt"
            | "por"
            | "pob"
            | "th"
            | "tha"
            | "hin"
    )
}

pub(crate) struct Pending {
    pub(crate) path: PathBuf,
    pub(crate) labelled: bool,
    pub(crate) unique_video: bool,
}

// Chinese statistics and library-language availability answer different questions.
#[derive(Default, Serialize)]
pub(crate) struct Inventory {
    pub(crate) sidecar: Option<&'static str>,
    pub(crate) target: bool,
    #[serde(skip)]
    pub(crate) obsolete: Vec<PathBuf>,
    #[serde(skip)]
    pub(crate) pending: Vec<Pending>,
    #[serde(skip)]
    pub(crate) check_timing_copy: bool,
}

impl Inventory {
    fn observe(
        &mut self,
        label: &str,
        status: &'static str,
        locale: &str,
        check: Option<(&Path, bool)>,
    ) {
        if self.sidecar.is_none() || status == "yes" || self.sidecar == Some("no") {
            self.sidecar = Some(status);
        }
        if self.target || partial(label) {
            return;
        }
        let labelled = language::matches(label, locale);
        if let Some((path, unique_video)) = check {
            if labelled || label.eq_ignore_ascii_case("srt") {
                self.pending.push(Pending {
                    path: path.to_owned(),
                    labelled,
                    unique_video,
                });
            }
        } else if labelled {
            self.target = true;
        }
    }
}

pub(crate) fn partial(label: &str) -> bool {
    // Chinese track labels often join the language and qualifier with no
    // separator. Match a whole qualifier, so 非强制 and 含强制字幕 stay usable.
    static CHINESE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?x)^
            (?:[简簡繁](?:[体體](?:中文)?|中(?:文)?)|中文|中英[双雙][语語])?
            (?:字幕)?
            (?:
                (?:[仅僅只][有含]?)?(?:[强強]制(?:翻[译譯]|[对對]白)?|招牌|[标標]牌|字幕牌)
              | [仅僅只][有含]?(?:[画畫]面文字|[标標][识識]|外[语語]|歌[词詞]|特效)
              | (?:[导導]演)?解[说說]|[导導]演[评評][论論]|[导導][评評]
            )
            (?:字幕)?(?:[轨軌]|版)?$",
        )
        .unwrap()
    });
    label.split(|c: char| !c.is_alphanumeric()).any(|word| {
        if word.is_ascii() {
            ["forced", "commentary", "signs"]
                .iter()
                .any(|marker| word.eq_ignore_ascii_case(marker))
        } else {
            word == "特效" || CHINESE.is_match(word)
        }
    })
}

pub(crate) fn hearing_impaired(label: &str) -> bool {
    let label = label.to_ascii_lowercase();
    [
        "hearing impaired",
        "hearing_impaired",
        "hearing-impaired",
        "sdh",
        "听障",
        "聽障",
    ]
    .iter()
    .any(|marker| label.contains(marker))
}

pub(crate) fn embedded(tracks: &Value, locale: &str) -> bool {
    tracks.as_array().is_some_and(|tracks| {
        tracks.iter().any(|track| {
            track["kind"] == "subtitle"
                && track["disposition"]["forced"] != 1
                && track["disposition"]["comment"] != 1
                && !track["title"].as_str().is_some_and(partial)
                && ["language", "title"].iter().any(|key| {
                    track[key]
                        .as_str()
                        .is_some_and(|label| language::matches(label, locale))
                })
        })
    })
}

// Index stems once. A subtitle is assigned only to the longest matching video stem.
pub(crate) fn index(
    files: &[File],
    captions: Vec<PathBuf>,
    imports: &mut Vec<(String, PathBuf, String)>,
    locale: &str,
    check_srt: bool,
) -> HashMap<String, Inventory> {
    let mut stems: HashMap<_, Vec<_>> = HashMap::new();
    for f in files {
        stems
            .entry(Path::new(&f.path).with_extension(""))
            .or_default()
            .push(&f.path);
    }
    let mut result = HashMap::<String, Inventory>::new();
    for path in captions {
        let Some(dir) = path.parent() else { continue };
        let Some(name) = path.file_name().and_then(|v| v.to_str()) else {
            continue;
        };
        let base = if folder(dir) {
            dir.parent().unwrap_or(dir)
        } else {
            dir
        };
        for (i, _) in name.rmatch_indices('.') {
            let Some(videos) = stems.get(&base.join(&name[..i])) else {
                continue;
            };
            let language = chinese(&name[i + 1..]);
            if videos.len() == 1
                && (language != "unknown" || !name[i + 1..].contains('.'))
                && !partial(&name[i + 1..])
                && (supported(&path) || Subtitle::path(&path) == Some(Subtitle::Pgs))
            {
                imports.push((videos[0].clone(), path.clone(), name[i + 1..].to_owned()));
            }
            for video in videos {
                result.entry((*video).clone()).or_default().observe(
                    &name[i + 1..],
                    language,
                    locale,
                    (check_srt
                        && Subtitle::path(&path) == Some(Subtitle::SubRip)
                        && (videos.len() == 1 || name[i + 1..].contains('.')))
                    .then_some((path.as_path(), videos.len() == 1)),
                );
            }
            break;
        }
    }
    result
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

// This only identifies candidates. Import code verifies ownership and
// the digest again against the file before archiving a previous language.
pub(crate) fn managed_tag(name: &str) -> Option<&str> {
    let (stem, ext) = name.rsplit_once('.')?;
    let (prefix, tag) = stem.rsplit_once('.')?;
    let canonical = language::tag(tag);
    if canonical.is_empty() {
        return None;
    }
    if prefix == "mymedia" {
        return (ext == "srt" && tag == canonical).then_some(tag);
    }
    let hash = prefix
        .strip_suffix(".sdh")
        .unwrap_or(prefix)
        .strip_prefix("import-")?;
    let expected = if canonical == "zh" {
        "zh-Hans"
    } else {
        canonical
    };
    (tag == expected && hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(tag)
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
    let mut imported = false;
    let mut generated = false;
    let target = language::tag(locale);
    for entry in entries.flatten() {
        let file = entry.path();
        let text = supported(&file)
            && file
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && (1..=8 << 20).contains(&m.len()));
        if !text && !bitmap(&file) {
            continue;
        }
        if let Some(name) = file.file_name().and_then(|n| n.to_str()) {
            let previous = status.entry(path.to_owned()).or_default();
            let managed = text.then(|| managed_tag(name)).flatten();
            let stale =
                !target.is_empty() && managed.is_some_and(|tag| language::tag(tag) != target);
            if managed.is_some() && !stale && name.ends_with(".srt") {
                imported |= name.starts_with("import-");
                generated |= name.starts_with("mymedia.");
                previous.check_timing_copy = imported && generated;
            }
            previous.observe(name, chinese(name), if stale { "" } else { locale }, None);
            if stale {
                previous.obsolete.push(file);
            }
        }
    }
}
