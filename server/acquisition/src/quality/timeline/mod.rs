//! A cut may only replace a verified, independently playable original.
//! Keep unsupported tracks, sidecars and ambiguous scenes on the old cut.
use self::audio::{Audio, decode};
use super::{safe, subtitles};
use crate::{
    Result,
    delivery::{ext, identity, probe},
    num,
    playback::run,
    s,
};
use media_organizer_core::disk::delivery as disk;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    process::Command,
};
use tempfile::Builder;

mod audio;
#[cfg(test)]
#[path = "../../../tests/unit/quality/timeline/tests.rs"]
pub(super) mod tests;

const UNMAPPED: &str = "剪辑场景缺失、重复或音频锚点不足，保留原版";
const CAPTIONS: &str = "剪辑字幕不匹配或无法可靠校时，保留原版";

pub(super) fn clear_sidecars(path: &Path) -> Result<()> {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or(CAPTIONS)?
        .to_lowercase();
    let parent = path.parent().ok_or(CAPTIONS)?;
    for entry in fs::read_dir(parent).map_err(|_| CAPTIONS)? {
        let file = entry.map_err(|_| CAPTIONS)?.path();
        if file.file_name().is_some_and(|name| {
            matches!(
                name.to_string_lossy().to_lowercase().as_str(),
                "subs" | "subtitles"
            )
        }) {
            for sub in fs::read_dir(&file).map_err(|_| CAPTIONS)? {
                let sub = sub.map_err(|_| CAPTIONS)?;
                if sub
                    .file_name()
                    .to_string_lossy()
                    .to_lowercase()
                    .starts_with(&stem)
                {
                    return Err(CAPTIONS);
                }
            }
        }
        if matches!(
            ext(&file).as_str(),
            "srt" | "ass" | "ssa" | "vtt" | "sub" | "idx" | "sup" | "smi" | "ttml"
        ) && file
            .file_name()
            .is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with(&stem))
        {
            return Err(CAPTIONS);
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
struct Cue {
    start: i64,
    end: i64,
    text: String,
}

fn stamp(s: &str) -> Result<i64> {
    let nums = s
        .split([':', ','])
        .map(str::parse::<i64>)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| CAPTIONS)?;
    match nums.as_slice() {
        &[h @ 0..=23, m @ 0..=59, s @ 0..=59, ms @ 0..=999] => {
            Ok(((h * 60 + m) * 60 + s) * 1000 + ms)
        }
        _ => Err(CAPTIONS),
    }
}
fn clock(ms: i64) -> String {
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}
fn captions(path: &Path, info: &Value) -> Result<Vec<Cue>> {
    if num(&info["subtitleCount"]) != 1
        || info["chinese"] != true
        || info["subtitleCodecs"][0] != "subrip"
    {
        return Err(CAPTIONS);
    }
    let bytes = run(
        Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-xerror",
                "-protocol_whitelist",
                "file",
                "-i",
            ])
            .arg(path)
            .args(["-map", "0:s:0", "-c:s", "copy", "-f", "srt", "pipe:1"]),
        120,
    )?;
    parse_bytes(bytes)
}
fn parse_bytes(bytes: Vec<u8>) -> Result<Vec<Cue>> {
    parse(
        &String::from_utf8(bytes)
            .map_err(|_| CAPTIONS)?
            .replace("\r\n", "\n"),
    )
}
fn parse(text: &str) -> Result<Vec<Cue>> {
    let mut out = vec![];
    for part in text.trim().split("\n\n") {
        let mut lines = part.lines();
        let (a, b) = lines
            .nth(1)
            .and_then(|l| l.split_once(" --> "))
            .ok_or(CAPTIONS)?;
        let cue = Cue {
            start: stamp(a)?,
            end: stamp(b)?,
            text: lines.collect::<Vec<_>>().join("\n"),
        };
        if cue.start >= cue.end
            || cue.text.trim().is_empty()
            || out.len() >= 5000
            || out.last().is_some_and(|c: &Cue| c.end > cue.start)
        {
            return Err(CAPTIONS);
        }
        out.push(cue)
    }
    if out.len() < 3
        || !out.iter().any(|c| {
            c.text
                .chars()
                .any(|ch| ('\u{3400}'..='\u{9fff}').contains(&ch))
        })
    {
        return Err(CAPTIONS);
    }
    Ok(out)
}

fn retime(track: &mut [Cue], audio: &Audio<'_>, duration: i64) -> Result<()> {
    let mut last = 0;
    if track[0].start > duration / 3
        || track.last().unwrap().end < duration * 2 / 3
        || !track
            .iter()
            .any(|cue| (duration / 3..=duration * 2 / 3).contains(&cue.start))
    {
        return Err(CAPTIONS);
    }
    for cue in track {
        let a = audio.locate(cue.start)?;
        let b = audio.locate(cue.end)?;
        if a < last || b <= a || (b - a).abs_diff(cue.end - cue.start) > 80 {
            return Err(CAPTIONS);
        }
        cue.start = a;
        cue.end = b;
        last = b;
    }
    Ok(())
}

pub(super) struct Edit {
    cues: Vec<Cue>,
    pub(super) mapped: Option<f64>,
    carry: bool,
}

pub(super) fn compare(
    old: &Path,
    src: &Path,
    current: &Value,
    actual: &Value,
    item: &Value,
) -> Result<Edit> {
    if item["separateCut"] != false
        || num(&item["resumeCount"]) > 1
        || !s(&item["subtitleLanguage"])
            .to_lowercase()
            .starts_with("zh")
        || ext(old) != "mkv"
        || !matches!(ext(src).as_str(), "mkv" | "bak")
        || num(&current["attachmentCount"]) > 0
        || num(&actual["attachmentCount"]) > 0
    {
        return Err(CAPTIONS);
    }
    clear_sidecars(old)?;
    let mut cues = captions(old, current)?;
    let old_pcm = decode(old)?;
    let new_pcm = decode(src)?;
    let audio = Audio::new(&old_pcm, &new_pcm)?;
    let duration = check_duration(current, actual, old_pcm.len(), new_pcm.len())?;
    retime(&mut cues, &audio, duration)?;
    let mapped = match item["resumePosition"].as_f64() {
        None => None,
        Some(0.) => Some(0.),
        Some(pos) => Some(audio.locate((pos * 1000.).round() as i64)? as f64 / 1000.),
    };
    let carry = num(&actual["subtitleCount"]) == 0;
    if !carry {
        let other = captions(src, actual)?;
        verify_track(&cues, other)?;
    }
    verify_samples(&audio, duration)?;
    Ok(Edit {
        cues,
        mapped,
        carry,
    })
}

fn check_duration(current: &Value, actual: &Value, old_len: usize, new_len: usize) -> Result<i64> {
    let duration = (current["duration"].as_f64().ok_or(UNMAPPED)? * 1000.) as i64;
    if (old_len as i64 * 5 / 2).abs_diff(duration) > 1000
        || (new_len as i64 * 5 / 2)
            .abs_diff((actual["duration"].as_f64().ok_or(UNMAPPED)? * 1000.) as i64)
            > 1000
    {
        return Err(UNMAPPED);
    }
    Ok(duration)
}

fn verify_track(cues: &[Cue], other: Vec<Cue>) -> Result<()> {
    if other.len() != cues.len()
        || cues.iter().zip(other).any(|(a, b)| {
            a.text != b.text || a.start.abs_diff(b.start) > 80 || a.end.abs_diff(b.end) > 80
        })
    {
        return Err(CAPTIONS);
    }
    Ok(())
}

fn verify_samples(audio: &Audio<'_>, duration: i64) -> Result<()> {
    let mut last = 0;
    let mut found = 0;
    let mut samples = 0;
    for t in (2000..duration - 1500).step_by(10000) {
        samples += 1;
        if let Ok(next) = audio.locate(t) {
            if next <= last {
                return Err(UNMAPPED);
            }
            last = next;
            found += 1;
        }
    }
    if found < 3 || found * 10 < samples * 9 {
        return Err(UNMAPPED);
    }
    Ok(())
}

fn write_track(text: &mut dyn Write, cues: &[Cue]) -> io::Result<()> {
    for (i, c) in cues.iter().enumerate() {
        writeln!(
            text,
            "{}\n{} --> {}\n{}\n",
            i + 1,
            clock(c.start),
            clock(c.end),
            c.text
        )?;
    }
    Ok(())
}

fn subtitle_io(_: io::Error) -> &'static str {
    CAPTIONS
}

impl Edit {
    fn verify_remux(&self, actual: &Value, output: &Value, track: Vec<Cue>) -> Result<()> {
        if track != self.cues
            || !subtitles::same_timing(actual, output)
            || [
                "width",
                "height",
                "codec",
                "audioCount",
                "languages",
                "channels",
            ]
            .iter()
            .any(|k| output[*k] != actual[*k])
        {
            return Err(CAPTIONS);
        }
        Ok(())
    }

    pub(super) fn stage(
        &self,
        old: &Path,
        src: &Path,
        current: &Value,
        actual: &Value,
        job: &Value,
    ) -> Result<disk::StagedFile> {
        if !self.carry {
            return disk::stage(src, old);
        }
        let mut text = Builder::new()
            .suffix(".srt")
            .tempfile()
            .map_err(subtitle_io)?;
        write_track(&mut text, &self.cues).map_err(subtitle_io)?;
        let tmp = disk::temporary(old)?;
        subtitles::remux(
            Command::new("ffmpeg")
                .args(["-nostdin", "-y", "-protocol_whitelist", "file", "-i"])
                .arg(src)
                .args(["-protocol_whitelist", "file", "-i"])
                .arg(text.path())
                .args([
                    "-map",
                    "0:V",
                    "-map",
                    "0:a",
                    "-map",
                    "1:s",
                    "-c",
                    "copy",
                    "-metadata:s:s:0",
                    "language=zho",
                    "-f",
                    "matroska",
                ])
                .arg(tmp.path()),
            "matroska",
        )?;
        let mut output = probe(tmp.path())?;
        self.verify_remux(actual, &output, captions(tmp.path(), &output)?)?;
        output["_verifiedEdit"] = json!(true);
        safe(current, &output, job, true)?;
        disk::sync_stage(&tmp)?;
        Ok(tmp)
    }
}

pub(crate) fn recover(st: &mut Value) -> Result<()> {
    let Some(intent) = st.get("_switching").cloned() else {
        return Ok(());
    };
    let path = Path::new(s(&intent["path"]));
    let actual = identity(path)?;
    if actual == intent["next"] {
        let k = s(&intent["itemId"]);
        let tag = s(&intent["tag"]);
        let restoring = intent["restoring"] == true;
        let suffix = if restoring { "replaced" } else { "bak" };
        let backup = identity(&path.with_file_name(format!(".quality-{tag}.{suffix}")))?;
        if backup[2] != intent["prior"][2] {
            return Err(UNMAPPED);
        }
        if !restoring {
            super::finish(st, k, "已升级", true);
        }
        super::record(
            st,
            k,
            &intent["prior"],
            actual,
            tag,
            (!restoring).then_some(&backup),
        );
        if !restoring {
            mark(st, k);
        }
    } else if actual != intent["prior"] {
        return Err(UNMAPPED);
    }
    crate::remove(st, "_switching");
    Ok(())
}

pub(super) fn mark(st: &mut Value, k: &str) {
    if let Some(last) = st["_revisions"][k]
        .as_array_mut()
        .and_then(|r| r.last_mut())
    {
        last["mapped"] = json!(true);
    }
}

pub(super) fn intent(
    item: &Value,
    path: &Path,
    tag: &str,
    prior: &Value,
    tmp: &disk::StagedFile,
    edit: &Edit,
    restoring: bool,
) -> Result<Value> {
    clear_sidecars(path)?;
    Ok(
        json!({"itemId":item["itemId"],"fingerprint":item["fingerprint"],"path":path,"prior":prior,"next":identity(tmp.path())?,
        "tag":tag,"restoring":restoring,"position":item["resumePosition"],"mapped":edit.mapped}),
    )
}
