//! Verify source identity and destination mounts again before publishing.
use crate::{
    Acquisition, Result,
    model::{self, busy, matches},
    num,
    quality::subtitles::synchronize,
    releases, remove, rows, s, var,
};
pub(crate) use media_organizer_core::disk::delivery::identity;
use media_organizer_core::{
    disk::delivery::{self as disk, CONFLICT, checked, metadata_identity, stage, verify_copy},
    intake,
};
pub(crate) use mymedia_subscriptions::file_names::{ext, stem, video};
use mymedia_subscriptions::model::single_special;
use regex::Regex;
use rustix::fs::{getxattr, statvfs};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};
use tempfile::TempDir;
use unicode_normalization::UnicodeNormalization;

pub(crate) mod feature;
mod replay;

const IO: &str = "媒体暂时无法读写";
fn io_error(_: io::Error) -> &'static str {
    IO
}
fn mount(key: &str) -> PathBuf {
    PathBuf::from(crate::config(key).unwrap_or_else(|_| {
        match key {
            "LIBRARY" => "library",
            "STAGE" => "downloads",
            "XUNLEI_STAGE" => "/xl-stage",
            _ => "",
        }
        .into()
    }))
}
pub fn root(kind: &str) -> Result<PathBuf> {
    let key = match kind {
        "anime" => "LIBRARY",
        "stage" => "STAGE",
        "xunlei" => "XUNLEI_STAGE",
        "movie" => "MOVIE_LIBRARY",
        "series" => "SERIES_LIBRARY",
        "av" => "AV_LIBRARY",
        _ => return Err("无效媒体类型"),
    };
    let err = "挂载标记缺失或目录无效";
    let base = mount(key);
    if base.as_os_str().is_empty() || !matches!(kind, "anime" | "stage") && !base.is_absolute() {
        return Err(err);
    }
    let path = std::path::absolute(base).map_err(|_| err)?;
    if !path.is_dir()
        || path.canonicalize().map_err(|_| err)? != path
        || if kind == "av" {
            path.file_name() != Some(".private-video".as_ref())
        } else {
            path.iter()
                .any(|x| x.eq_ignore_ascii_case(".private-video"))
        }
    {
        return Err(err);
    }
    let mut value = [0u8; 1];
    if !(getxattr(&path, "user.media-subscriptions-root", &mut value[..]) == Ok(1)
        && value == *b"1"
        || path
            .join(".media-subscriptions-root")
            .symlink_metadata()
            .is_ok_and(|m| m.is_file()))
    {
        return Err(err);
    }
    let a = path.metadata().map_err(|_| err)?;
    for k in [
        "LIBRARY",
        "STAGE",
        "XUNLEI_STAGE",
        "MOVIE_LIBRARY",
        "SERIES_LIBRARY",
        "AV_LIBRARY",
    ] {
        if k == key || mount(k).as_os_str().is_empty() {
            continue;
        }
        if let Ok(other) = mount(k).canonicalize()
            && (other
                .metadata()
                .is_ok_and(|b| b.dev() == a.dev() && b.ino() == a.ino())
                || path.starts_with(&other)
                || other.starts_with(&path))
        {
            return Err("下载目录和媒体库必须相互独立");
        }
    }
    Ok(path)
}
pub fn guard(kind: &str) -> Result<()> {
    let d = statvfs(root(kind)?).map_err(|_| IO)?;
    if d.f_bavail.saturating_mul(d.f_frsize)
        < var("MIN_GIB")
            .parse::<u64>()
            .unwrap_or(5)
            .saturating_mul(1 << 30)
    {
        return Err("磁盘空间不足");
    }
    Ok(())
}
fn invalid_name(name: &str) -> bool {
    name.starts_with('.') || name.contains(['/', '\\']) || name.is_empty()
}
fn work(show: &Value) -> intake::Work<'_> {
    intake::Work {
        kind: s(&show["kind"]),
        title: s(&show["title"]),
        season: num(&show["season"]) as u32,
    }
}

fn directory(show: &Value) -> Result<PathBuf> {
    let path = work(show).folder(&root(s(&show["kind"]))?)?;
    checked(&path)?;
    Ok(path)
}
pub(crate) fn files(path: &Path, depth: usize, strict: bool, out: &mut Vec<PathBuf>) -> Result<()> {
    for item in path.read_dir().map_err(io_error)? {
        let item = item.map_err(io_error)?;
        let ty = item.file_type().map_err(io_error)?;
        if strict && ty.is_symlink() {
            return Err("拒绝符号链接");
        }
        if item.file_name().to_string_lossy().starts_with('.') && !strict {
            continue;
        }
        if ty.is_file() {
            out.push(item.path())
        } else if ty.is_dir() && depth > 0 {
            files(&item.path(), depth - 1, strict, out)?
        } else if strict {
            return Err("下载目录含未核验的文件或子目录");
        }
        if out.len() > 100000 {
            return Err("目录文件过多");
        }
    }
    Ok(())
}
fn anime_files(folder: &Path, v: &Value) -> Result<Vec<(i64, PathBuf)>> {
    let root = folder.parent().and_then(Path::parent).ok_or(IO)?;
    let season = num(&v["season"]);
    let title = s(&v["title"]);
    let normalized = title.nfkc().collect::<String>();
    let parts = Regex::new(r"(?i)^(.+?)(?: *\(([0-9]{4})\))?(?: *\[tmdbid=([1-9][0-9]{0,11})\])?$")
        .unwrap();
    let raw = parts.captures(&normalized).ok_or(IO)?;
    let marker = Regex::new(r"(?i)\[(tmdbid|bangumiid)=([0-9]+)\]").unwrap();
    let organized = Regex::new(
        r"(?i)^(.+?)[ ._]S([0-9]{1,3})E([0-9]{1,4})(?: \[(?:tmdbid|bangumiid)=[0-9]+\])?$",
    )
    .unwrap();
    let original = root.join(title).join(format!("Season {season}"));
    let mut folders = BTreeSet::from([folder.to_owned(), original.clone()]);
    for name in [title, &normalized, &raw[1], &model::name(v)] {
        if invalid_name(name) || name.trim() != name {
            continue;
        }
        for n in [format!("{season}"), format!("{season:02}")] {
            folders.insert(root.join(name).join(format!("Season {n}")));
        }
    }
    let mut out = vec![];
    let mut seen = BTreeSet::new();
    for dir in folders {
        if !dir.is_dir() || checked(&dir).is_err() {
            continue;
        }
        let mut paths = vec![];
        files(&dir, 0, false, &mut paths)?;
        for path in paths
            .into_iter()
            .filter(|p| video(p) && disk::regular(p).is_ok())
        {
            let name = stem(&path).nfkc().collect::<String>();
            if marker.captures_iter(&name).any(|c| {
                if c[1].eq_ignore_ascii_case("tmdbid") {
                    raw.get(3).map(|x| x.as_str()) != Some(&c[2])
                } else {
                    num(&v["bgm"]) <= 0 || c[2].parse::<i64>().ok() != Some(num(&v["bgm"]))
                }
            }) {
                continue;
            }
            let Some((sn, n)) = releases::episode(&name) else {
                continue;
            };
            if n <= 0 || sn != season || single_special(v) && n != num(&v["start"]) {
                continue;
            }
            let primary = dir == folder || dir == original;
            if let Some(m) = organized.captures(&name) {
                // The organized name always starts with a non-empty work title.
                let work = parts.captures(&m[1]).ok_or(IO)?;
                if work[1] != raw[1] && !primary {
                    continue;
                }
                if work[1] == raw[1]
                    && let Some(year) = work.get(2)
                    && (!primary || raw.get(2).is_some())
                    && Some(year.as_str()) != raw.get(2).map(|x| x.as_str())
                {
                    continue;
                }
            } else if !primary {
                continue;
            }
            let stat = path.metadata().map_err(io_error)?;
            if seen.insert((stat.dev(), stat.ino())) {
                out.push((n, path))
            }
        }
    }
    Ok(out)
}
// Flat library naming removes both year and provider ID. Keep the identity
// on the delivered copy only. Never relax matching for a remote release.
const MOVIE_REF: &str = "user.media-subscriptions-movie";

fn movie_stamp(show: &Value, stat: &fs::Metadata) -> Option<String> {
    let reference = s(&show["ref"]);
    if show["kind"] != "movie" || !matches(r"^(tmdb:|wikidata:Q)[1-9][0-9]{0,11}$", reference) {
        return None;
    }
    Some(format!(
        "{reference}:{}:{}:{}",
        stat.len(),
        stat.mtime(),
        stat.mtime_nsec()
    ))
}

pub(crate) fn mark_movie(show: &Value, file: &File) {
    if let Some(stamp) = file
        .metadata()
        .ok()
        .and_then(|stat| movie_stamp(show, &stat))
    {
        // Filesystems without extended attributes retain normal name matching.
        disk::mark(file, MOVIE_REF, &stamp);
    }
}

fn organized_movie(show: &Value, path: &Path, title: &str) -> bool {
    if show["kind"] != "movie" || !title.nfkc().eq(s(&show["title"]).nfkc()) {
        return false;
    }
    let mut data = [0; 128];
    let Ok(len) = getxattr(path, MOVIE_REF, &mut data[..]) else {
        return false;
    };
    path.symlink_metadata()
        .ok()
        .filter(|stat| stat.is_file())
        .and_then(|stat| movie_stamp(show, &stat))
        .is_some_and(|stamp| data[..len] == *stamp.as_bytes())
}

// A receipt with no location is a legacy record. Only a verified missing
// path is evidence of loss. Never turn permission or mount errors into gaps.
pub(crate) fn present(kind: &str, receipt: &Value) -> Result<bool> {
    let Some(raw) = receipt["path"].as_str() else {
        return Ok(true);
    };
    let base = root(kind)?;
    let remapped = receipt["_organized"].as_str().map(|name| base.join(name));
    let path = remapped.as_deref().unwrap_or_else(|| Path::new(raw));
    if !path.starts_with(&base)
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("交付路径与当前媒体库不符");
    }
    checked(path.parent().ok_or(IO)?)?;
    match path.symlink_metadata() {
        Ok(m) if m.is_file() && m.len() > 0 => {
            let actual = metadata_identity(&m);
            Ok(
                !receipt["identity"].is_array()
                    || rows(&actual)[1..] == *rows(&receipt["identity"]),
            )
        }
        Ok(_) => Err("请核对已交付文件"),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(IO),
    }
}

pub fn inventory(show: &Value) -> Result<BTreeSet<i64>> {
    let kind = s(&show["kind"]);
    let base = root(kind)?;
    // A read-only inventory can inspect both legacy spellings. Publication
    // always requires a unique real season directory.
    if kind == "anime" {
        let title = intake::title(kind, s(&show["title"]))?;
        let season = media_organizer_core::naming::Season {
            title,
            number: num(&show["season"]) as u32,
            year: "",
        };
        let folder = season
            .folder(&base)
            .unwrap_or_else(|_| base.join(title).join(season.default_name()));
        return Ok(anime_files(&folder, show)?
            .into_iter()
            .map(|(n, _)| n)
            .collect());
    }
    let mut have = BTreeSet::new();
    let mut paths = vec![];
    for entry in base.read_dir().map_err(io_error)? {
        let entry = entry.map_err(io_error)?;
        let ty = entry.file_type().map_err(io_error)?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if ty.is_file() {
            paths.push(entry.path())
        } else if ty.is_dir()
            && (kind == "av"
                || kind == "series" && entry.file_name() == s(&show["title"])
                || ["title", "originalTitle", "_english"].iter().any(|k| {
                    let t = crate::catalog::terms(s(&show[*k])).to_lowercase();
                    !t.is_empty()
                        && crate::catalog::terms(&entry.file_name().to_string_lossy())
                            .to_lowercase()
                            .starts_with(&t)
                }))
        {
            files(&entry.path(), 2, false, &mut paths)?
        }
    }
    for p in paths
        .iter()
        .filter(|p| video(p) && disk::regular(p).is_ok())
    {
        let title = stem(p);
        if let Some(n) = releases::number(show, &title) {
            have.insert(n);
        } else if organized_movie(show, p, &title) {
            have.insert(1);
        }
    }
    Ok(have)
}
pub fn probe(p: &Path) -> Result<Value> {
    inspect(p, true)
}
pub(crate) fn audio_language(raw: &str) -> String {
    let tag = raw.trim().to_ascii_lowercase();
    match tag.split(['-', '_']).next().unwrap() {
        "" | "und" => "und",
        "ja" | "jpn" => "jpn",
        "zh" | "chi" | "zho" | "chs" | "cht" => "zho",
        "en" | "eng" => "eng",
        "ko" | "kor" => "kor",
        "fr" | "fre" | "fra" => "fra",
        "de" | "ger" | "deu" => "deu",
        _ => return tag,
    }
    .to_owned()
}
// Matroska commonly stores the stream endpoint as a tag. A subtitle cue or
// an attachment may extend format.duration without extending either A/V stream.
pub(crate) fn stream_duration(stream: &Value) -> Option<f64> {
    let valid = |d: &f64| d.is_finite() && *d > 0.;
    if let Some(d) = s(&stream["duration"]).parse::<f64>().ok().filter(valid) {
        return Some(d);
    }
    let mut fields = s(&stream["tags"]["DURATION"]).split(':');
    let h = fields.next()?.parse::<u32>().ok()?;
    let m = fields.next()?.parse::<u32>().ok()?;
    let sec = fields.next()?.parse::<f64>().ok()?;
    if fields.next().is_some() || m >= 60 || !(0.0..60.).contains(&sec) {
        return None;
    }
    Some(f64::from(h) * 3600. + f64::from(m) * 60. + sec).filter(valid)
}

fn inspect(p: &Path, require_audio: bool) -> Result<Value> {
    let before = identity(p)?;
    let err = "视频检测失败";
    let output=crate::playback::run_checked(Command::new("ffprobe").args(["-v","error","-protocol_whitelist","file","-show_entries","stream=codec_type,codec_name,width,height,pix_fmt,color_transfer,channels,duration:stream_disposition=attached_pic:stream_tags=language,DURATION:format=duration","-of","json"]).arg(p),90,"正片无法解析");
    if identity(p)? != before {
        return Err(err);
    }
    let data: Value = serde_json::from_slice(&output?).map_err(|_| err)?;
    let streams = rows(&data["streams"]);
    let duration = s(&data["format"]["duration"])
        .parse::<f64>()
        .map_err(|_| err)?;
    let videos: Vec<_> = streams
        .iter()
        .filter(|v| v["codec_type"] == "video" && v["disposition"]["attached_pic"] != 1)
        .collect();
    let audio: Vec<_> = streams
        .iter()
        .filter(|v| v["codec_type"] == "audio" && v["codec_name"].is_string())
        .collect();
    let subs: Vec<_> = streams
        .iter()
        .filter(|v| v["codec_type"] == "subtitle")
        .map(|v| v["tags"]["language"].as_str().unwrap_or("und"))
        .collect();
    if videos.len() > 1 {
        return Err("视频包含多个画面轨道，请人工确认");
    }
    if videos.is_empty()
        || !duration.is_finite()
        || duration <= 0.0
        || require_audio && audio.is_empty()
    {
        return Err("需要单一正片视频、有效时长和音轨");
    }
    let v = videos[0];
    if num(&v["height"]) <= 0 || num(&v["width"]) <= 0 {
        return Err(err);
    }
    let timings = std::iter::once(v)
        .chain(audio.iter().copied())
        .map(stream_duration)
        .collect::<Option<Vec<_>>>();
    let duration = timings
        .as_ref()
        .map(|d| d.iter().copied().fold(0., f64::max))
        .unwrap_or(duration);
    let languages: Vec<_> = audio
        .iter()
        .map(|v| audio_language(s(&v["tags"]["language"])))
        .collect();
    let color = match s(&v["color_transfer"]) {
        "smpte2084" => "HDR PQ",
        "arib-std-b67" => "HLG",
        "bt709" => "SDR",
        x => x,
    };
    let depth = Regex::new(r"(9|10|12|14|16)(?:le|be)$")
        .unwrap()
        .captures(s(&v["pix_fmt"]))
        .map(|c| format!("{} bit", &c[1]))
        .unwrap_or_else(|| s(&v["pix_fmt"]).into());
    let tracks = audio
        .iter()
        .zip(&languages)
        .map(|(a, l)| {
            format!(
                "{l} {} {} 声道",
                s(&a["codec_name"]).to_uppercase(),
                num(&a["channels"])
            )
        })
        .collect::<Vec<_>>()
        .join(" / ");
    Ok(
        json!({"subtitleCount":subs.len(),"subtitleCodecs":streams.iter().filter(|x|x["codec_type"]=="subtitle").map(|x|s(&x["codec_name"])).collect::<Vec<_>>(),"audioCount":audio.len(),"attachmentCount":streams.iter().filter(|x|x["codec_type"]=="attachment").count(),"height":v["height"],"width":v["width"],"codec":s(&v["codec_name"]).to_uppercase(),"color":color,"depth":depth,"audio":tracks,"subtitles":if subs.is_empty(){"无内封字幕".into()}else{subs.join(" / ")},"duration":duration,"streamDurations":timings,"bitrate":(num(&before[2])as f64*8./duration).round()as i64,"size":before[2],"medium":ext(p).to_uppercase(),"languages":languages,"channels":audio.iter().map(|x|num(&x["channels"])).max(),"chinese":subs.iter().any(|x|matches!(*x,"chi"|"zho"|"zh"|"chs"|"cht"))}),
    )
}
const AMBIGUOUS: &str = "需人工确认多文件或空任务";
fn validate_sample(main: &Path, clip: &Path, title: &str) -> Result<()> {
    let folder = clip.parent().ok_or(AMBIGUOUS)?;
    let name = stem(clip).to_lowercase();
    let pattern = Regex::new(r"[ ._-]sample(-[a-z0-9]+)?$").unwrap();
    let size = num(&identity(clip)?[2]);
    if folder.parent() != main.parent()
        || !folder
            .file_name()
            .is_some_and(|f| f.eq_ignore_ascii_case("sample"))
        || ext(clip) != ext(main)
        || !pattern.is_match(&name)
        || pattern.replace(&name, "$1") != title
        || size > 64 << 20
        || size.saturating_mul(20) > num(&identity(main)?[2])
    {
        return Err(AMBIGUOUS);
    }
    Ok(())
}
fn filter_sample(base: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    let sample = |p: &Path| {
        p.strip_prefix(base)
            .ok()
            .and_then(Path::parent)
            .is_some_and(|d| d.iter().any(|c| c.eq_ignore_ascii_case("sample")))
    };
    let (samples, features): (Vec<_>, Vec<_>) =
        paths.iter().filter(|p| video(p)).partition(|p| sample(p));
    let [main] = features.as_slice() else {
        return Err(AMBIGUOUS);
    };
    let title = stem(main).to_lowercase();
    if !samples.is_empty() {
        let [clip] = samples.as_slice() else {
            return Err(AMBIGUOUS);
        };
        validate_sample(main, clip, &title)?;
    }
    let caption = Regex::new(r"(?:^|[ ._-])sample(?:$|[ ._-])").unwrap();
    paths.retain(|p| {
        !sample(p)
            && (video(p) || !caption.is_match(stem(p).to_lowercase().trim_start_matches(&title)))
    });
    Ok(())
}
fn filter_extras(show: &Value, base: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    let videos = paths.iter().filter(|p| video(p)).collect::<Vec<_>>();
    if videos.len() <= 1 {
        return Ok(());
    }
    let multiple = videos.len() > 2;
    let Some(path) = videos
        .iter()
        .find(|p| releases::number(show, &stem(p)) == Some(1))
    else {
        return Err(AMBIGUOUS);
    };
    let main = path.to_path_buf();
    let folder = main.parent().ok_or(AMBIGUOUS)?;
    let name = folder
        .file_name()
        .and_then(|x| x.to_str())
        .ok_or(AMBIGUOUS)?;
    let size = num(&identity(&main)?[2]);
    if videos.len() > 5
        || ext(&main) != "mp4"
        || folder.parent() != Some(base)
        || releases::number(show, name) != Some(1)
        || size < 512 << 20
        || probe(&main)?["duration"].as_f64().unwrap_or_default() < 2400.
    {
        return Err(AMBIGUOUS);
    }
    let mut sum = 0;
    for clip in videos.into_iter().filter(|p| **p != main) {
        let title = stem(clip).nfkc().collect::<String>();
        let bytes = num(&identity(clip)?[2]);
        if clip.parent() != Some(folder)
            || ext(clip) != "mp4"
            || bytes > if multiple { 32 << 20 } else { 4 << 20 }
            || matches(
                r"(?i)^[\d ._-]+$|[a-z]{1,9}[ ._-]*[0-9]{3,}|(?:^|[ ._-])(?:[ab]|\d{1,3}|cd|dvd|dis[ck]|part|pt|vol|[248]k|[uf]?hd|hdr|sd|remux|blu[ ._-]?ray|hevc|avc|[hx]26[45]|v\d+)(?:$|[ ._-])|[0-9]{3,4}[pix]|高清|画质|畫質|版本|分段|合集|[上下前后後](?:部|篇|半)|第.+部",
                &title,
            )
            || multiple
                && !matches(
                    "(?i)直播|社[区區]|[广廣]告|入口|[导導]航|宣[传傳]|公告|地址|[网網]址|promo|trailer",
                    &title,
                )
        {
            return Err(AMBIGUOUS);
        }
        let seconds = inspect(clip, false)?["duration"]
            .as_f64()
            .ok_or(AMBIGUOUS)?;
        if if multiple {
            seconds >= 91.
        } else {
            seconds > 30.
        } {
            return Err(AMBIGUOUS);
        }
        sum += bytes;
    }
    if sum * if multiple { 100 } else { 1000 } > size {
        return Err(AMBIGUOUS);
    }
    let prefix = stem(&main);
    paths.retain(|p| {
        *p == main
            || !video(p)
                && p.parent()
                    .is_some_and(|d| d == folder || d == folder.join("Subs"))
                && (stem(p) == prefix || stem(p).starts_with(&format!("{prefix}.")))
                && releases::number(show, &stem(p)) == Some(1)
    });
    Ok(())
}
pub fn candidate(show: &Value, j: &Value) -> Result<(PathBuf, Vec<PathBuf>)> {
    let tag = s(&j["tag"]);
    if !matches(r"^[a-zA-Z0-9][a-zA-Z0-9_.-]*$", tag) {
        return Err("下载目录映射错误");
    }
    let base = root(if j["_xl"].is_object() {
        "xunlei"
    } else {
        "stage"
    })?
    .join(tag);
    checked(&base)?;
    if !base.exists() {
        return Err("下载目录尚未同步");
    }
    let mut paths = vec![];
    files(&base, 12, true, &mut paths)?;
    if let Some(wanted) = j["_wanted"].as_array().filter(|_| j["_partial"] != true) {
        // qBittorrent can materialize partial neighbouring files for shared pieces.
        paths.retain(|p| {
            wanted
                .iter()
                .any(|row| p.strip_prefix(&base).ok() == Some(Path::new(s(&row[0]))))
        });
        for row in wanted {
            let p = paths
                .iter()
                .find(|p| p.strip_prefix(&base).ok() == Some(Path::new(s(&row[0]))))
                .ok_or("下载目录尚未同步")?;
            if identity(p)?[2] != row[1] {
                return Err("下载文件大小与清单不符");
            }
        }
    }
    if j["_pack"].is_object() {
        crate::season_packs::select(show, j, &base, &mut paths)?;
    } else if j["_file"].is_null() {
        match s(&show["kind"]) {
            "movie" | "series" | "anime" => feature::filter(show, &base, &mut paths)?,
            "av" => filter_extras(show, &base, &mut paths)?,
            _ => {}
        }
    }
    let videos: Vec<_> = paths
        .iter()
        .filter(|x| video(x) || j["_disc"] == true && ext(x) == "iso")
        .collect();
    let [path] = videos.as_slice() else {
        return Err("需人工确认多文件或空任务");
    };
    let n = num(&j["n"]);
    if j["_file"].is_object() {
        crate::archive::verify(show, j, path, &base)?;
    } else if show["kind"] != "anime" && releases::number(show, &stem(path)) != Some(n) {
        return Err("视频文件与订阅不匹配，请人工确认");
    }
    if show["kind"] == "anime"
        && releases::episode(&stem(path)).is_some_and(|(season, number)| {
            season != num(&show["season"]) || number != n && number != num(&j["ep"])
        })
    {
        return Err("视频文件与订阅不匹配，请人工确认");
    }
    Ok((path.to_path_buf(), paths))
}
pub struct Prepared {
    source: PathBuf,
    original: Value,
    prepared: Option<(TempDir, PathBuf)>,
}
pub struct Work {
    binding: Value,
    worker: Receiver<Result<Prepared>>,
}
pub fn prepare_archive(service: &Acquisition, show: &Value, j: &Value) -> Result<Option<Prepared>> {
    let binding = json!([j["tag"], j["hash"], j["n"], j["url"], j["_file"], show]);
    let mut slot = service.archive.lock().map_err(|_| IO)?;
    if let Some(work) = slot.as_ref() {
        if work.binding[0] != j["tag"] {
            let owner = service.read();
            let pending = &owner["jobs"][s(&work.binding[0])];
            if pending["state"] == "核验文件" && pending["_manual"] != true {
                return Ok(None);
            }
        }
        let result = match work.worker.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return Ok(None),
            Err(TryRecvError::Disconnected) => Err(IO),
        };
        let old = slot.take().ok_or(IO)?;
        if old.binding == binding {
            return result.map(Some);
        }
    }
    let (show, job, wake) = (show.clone(), j.clone(), service.wake.clone());
    let (send, worker) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let result = (|| {
            let (source, _) = candidate(&show, &job)?;
            let original = identity(&source)?;
            let prepared = crate::playback::prepare(&source, &show, &job)?;
            Ok(Prepared {
                source,
                original,
                prepared,
            })
        })();
        let _ = send.send(result);
        let _ = wake.try_send(());
    });
    *slot = Some(Work { binding, worker });
    Ok(None)
}
// Revalidate both inputs after staging: a remux may still be intact when
// the downloader has already replaced the original file.
fn verify_install(
    show: &Value,
    folder: &Path,
    (src, source_id): (&Path, &Value),
    (source, original): (&Path, &Value),
    n: i64,
    present: bool,
) -> Result<()> {
    if directory(show)? != folder
        || identity(src)? != *source_id
        || identity(source)? != *original
        || inventory(show)?.contains(&n) != present
    {
        return Err(CONFLICT);
    }
    Ok(())
}
pub fn install(show: &Value, j: &Value, old: &Value, ready: Option<Prepared>) -> Result<Value> {
    let kind = s(&show["kind"]);
    guard(kind)?;
    let (source, original, prepared, files) = if let Some(work) = ready {
        if identity(&work.source)? != work.original
            || !work.source.starts_with(root("stage")?.join(s(&j["tag"])))
        {
            return Err(CONFLICT);
        }
        (work.source, work.original, work.prepared, vec![])
    } else {
        let (source, files) = candidate(show, j)?;
        let original = identity(&source)?;
        (source, original, None, files)
    };
    let src = prepared
        .as_ref()
        .map_or_else(|| source.clone(), |(_, path)| path.clone());
    let source_id = identity(&src)?;
    let spec = probe(&src)?;
    if kind == "anime" && show["automatic"] == true && num(&spec["height"]) < 1080 {
        return Err("实测视频分辨率不足，已阻止入库");
    }
    let n = num(&j["n"]);
    let library = root(kind)?;
    let plan = work(show).organize(
        &library,
        n,
        &src,
        files
            .iter()
            .filter(|p| matches!(ext(p).as_str(), "ass" | "srt" | "ssa" | "vtt" | "sup"))
            .map(PathBuf::as_path),
    )?;
    let dest = plan.video;
    let folder = dest.parent().ok_or(IO)?.to_owned();
    checked(&folder)?;
    let present = inventory(show)?.contains(&n);
    let mut backup = String::new();
    let mut upgrade = None;
    let replayable = old.is_null() && kind != "av" && prepared.is_none() && show["enabled"] == true;
    if dest.exists() && replayable {
        return replay::receipt(j, &source, &dest, &library, &plan.subtitles);
    }
    if present || dest.exists() {
        let prior = identity(&dest).map_err(|_| CONFLICT)?;
        if kind != "anime"
            || show["upgrade"] != true
            || rows(&show["locked"]).contains(&json!(n))
            || num(&old["score"]) >= num(&j["score"])
            || anime_files(&folder, show)?
                .iter()
                .filter(|(ep, _)| *ep == n)
                .count()
                != 1
            || Path::new(s(&old["path"])) != dest
            || rows(&prior)[1..] != *rows(&old["identity"])
            || old.get("device").is_some_and(|device| *device != prior[0])
        {
            return Err(CONFLICT);
        }
        backup = folder
            .join(format!(".{}.bak", s(&j["tag"])))
            .to_string_lossy()
            .into_owned();
        // Feed upgrades have no catalogue binding for an atomic resume change.
        // Leave alternate edits to the catalogue-bound quality worker.
        let current = probe(&dest)?;
        if Path::new(&backup).exists()
            || num(&current["height"]) > num(&spec["height"])
            || synchronize(
                &dest,
                &src,
                current["duration"].as_f64().ok_or(CONFLICT)?,
                spec["duration"].as_f64().ok_or(CONFLICT)?,
            )
            .is_err()
        {
            return Err(CONFLICT);
        }
        upgrade = Some(prior);
    }
    let mut staged = vec![];
    let mut copies = vec![];
    for (f, path) in plan.subtitles {
        if path.exists() && replayable {
            let original = identity(f)?;
            let published = replay::confirm(j, &original, &path)?;
            copies.push(json!([f, original, path, published]));
            continue;
        }
        if path.exists() || staged.iter().any(|(_, p)| *p == path) {
            return Err("字幕冲突");
        }
        let stamp = identity(f)?;
        let tmp = stage(f, &path)?;
        replay::bind(tmp.as_file(), j, &stamp)?;
        let metadata = tmp.as_file().metadata().map_err(io_error)?;
        verify_copy(f, stamp.clone(), metadata.len())?;
        copies.push(json!([f, stamp, path, metadata_identity(&metadata)]));
        staged.push((tmp, path))
    }
    let tmp = stage(&src, &dest)?;
    mark_movie(show, tmp.as_file());
    // Install the receipt before publication. The watch event can precede
    // persistence of the completed job, even for an entire season pack.
    let relative = dest
        .strip_prefix(&library)
        .ok()
        .and_then(Path::to_str)
        .ok_or(IO)?;
    let stat = tmp.as_file().metadata().map_err(io_error)?;
    let receipt = subscription_core::path_receipt(
        relative,
        stat.ino(),
        stat.len(),
        stat.mtime(),
        stat.mtime_nsec(),
    );
    disk::mark(tmp.as_file(), subscription_core::ORGANIZED_PATH, &receipt);
    replay::bind(tmp.as_file(), j, &original)?;
    verify_install(
        show,
        &folder,
        (&src, &source_id),
        (&source, &original),
        n,
        present,
    )?;
    let current = disk::publish(
        tmp,
        &dest,
        staged,
        upgrade.as_ref().map(|prior| (Path::new(&backup), prior)),
    )?;
    copies.push(json!([source, original, dest, current]));
    let mut prev = if old.is_object() {
        old.clone()
    } else {
        json!({})
    };
    remove(&mut prev, "backup");
    remove(&mut prev, "previous");
    let mut receipt = json!({"_copies":copies,"score":j["score"],"url":j["url"],"path":dest,"identity":&rows(&current)[1..],"backup":backup,"previous":prev});
    if kind != "av" {
        receipt["_organized"] = json!(relative);
    }
    receipt["device"] = current[0].clone();
    Ok(receipt)
}
pub fn rollback(st: &mut Value, key: &str, n: i64) -> Result<()> {
    let v = &st["shows"][key].clone();
    if v["kind"] != "anime" {
        return Err("影视订阅不覆盖旧文件");
    }
    let r = &st["history"][key][n.to_string()];
    let target = Path::new(s(&r["path"]));
    let backup = Path::new(s(&r["backup"]));
    let folder = directory(v)?;
    if busy(st, key).contains(&n)
        || target.parent() != Some(&folder)
        || backup.parent() != Some(&folder)
    {
        return Err("文件已变化或任务未结束");
    }
    let current = identity(target)?;
    let previous = identity(backup)?;
    if rows(&current)[1..] != *rows(&r["identity"])
        || rows(&previous)[1..] != *rows(&r["previous"]["identity"])
    {
        return Err("文件已变化或任务未结束");
    }
    disk::restore(backup, target, &previous, &current)?;
    st["history"][key][n.to_string()] = r["previous"].clone();
    let mut locked = rows(&v["locked"]).to_vec();
    locked.push(json!(n));
    st["shows"][key]["locked"] = json!(locked);
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/delivery/tests.rs"]
mod tests;
