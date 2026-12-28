//! Optional on-device word timestamps for otherwise inconclusive energy checks.
pub(super) use self::chinese::Chinese;
use super::{super::tool, audio};
use crate::{
    db,
    media::captions,
    resources,
    subtitles::{Task, providers, setting},
};
use serde::Deserialize;
use std::time::Duration;
use subtitle_core::{
    Cue,
    timing::{
        Alignment, japanese,
        speech::{Clip, SECONDS, Script, Word},
    },
};
use tokio::{fs, io::AsyncReadExt, process::Command, time::timeout};

mod chinese;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Words,
    Japanese,
    Chinese,
}

#[derive(Default)]
pub(super) struct Evidence {
    clips: Option<Vec<Clip>>,
    alternative: Option<Vec<Clip>>,
}

impl Evidence {
    pub(super) async fn compare(
        &mut self,
        t: &Task,
        cues: &[Cue],
        conflict: bool,
    ) -> Option<Alignment> {
        let model = setting("MYMEDIA_WHISPER_MODEL")?;
        let script = Script::new(cues);
        if self.clips.is_none() {
            let starts = script.windows(t.duration)?;
            self.clips = Some(dialogue(t, starts, &model).await.unwrap_or_default());
        }
        let clips = self.clips.as_deref()?;
        let mut alignment = script.compare(clips);
        // The rejected cut may have selected silent or sparse regions of the
        // correct cut. Allow one new pair per task, including failed attempts.
        if conflict && alignment == Alignment::Inconclusive && clips.len() == 2 {
            if self.alternative.is_none() {
                let starts = script.windows(t.duration)?;
                if starts == [clips[0].start, clips[1].start] {
                    return None;
                }
                self.alternative = Some(dialogue(t, starts, &model).await.unwrap_or_default());
            }
            alignment = script.compare(self.alternative.as_deref()?);
        }
        (alignment != Alignment::Inconclusive).then_some(alignment)
    }
}

async fn dialogue(t: &Task, starts: [u32; 2], model: &str) -> Option<Vec<Clip>> {
    let architecture = preset(model).await?;
    let mut clips = Vec::new();
    for start in starts {
        if !t.valid() || (t.auto_fill && !t.auto_enabled()) {
            return None;
        }
        clips.push(recognize(t, start, model, architecture, Mode::Words).await?);
    }
    Some(clips)
}

#[derive(Default)]
pub(super) struct Japanese {
    attempted: Vec<u32>,
    clips: Vec<Clip>,
}

async fn multilingual_model() -> Option<(String, &'static str)> {
    let model = setting("MYMEDIA_WHISPER_MODEL")?;
    let architecture = preset(&model).await?;
    (!architecture.ends_with(".en")).then_some((model, architecture))
}

pub(super) async fn available() -> bool {
    if multilingual_model().await.is_none() {
        return false;
    }
    for (name, flag) in [("whisper-cli", "--help"), ("ffmpeg", "-version")] {
        if !matches!(timeout(Duration::from_secs(5), tool(name).arg(flag).status()).await,
                     Ok(Ok(status)) if status.success())
        {
            return false;
        }
    }
    true
}

impl Japanese {
    // Don't let a truncated candidate exhaust the budget for later releases.
    // Keep both successful and failed starts so each clip is decoded at most once.
    pub(super) fn additional(&self, mut starts: Vec<u32>, duration: f64) -> Vec<u32> {
        if starts.len() < 3 || f64::from(starts[starts.len() - 1] - starts[0]) < duration / 3. {
            return Vec::new();
        }
        starts.retain(|start| !self.attempted.contains(start));
        let left = japanese::REGIONS.saturating_sub(self.attempted.len());
        if starts.len() > left {
            starts.sort_by_key(|start| {
                std::cmp::Reverse(
                    self.clips
                        .iter()
                        .map(|clip| clip.start.abs_diff(*start))
                        .min(),
                )
            });
            starts.truncate(left);
        }
        starts
    }

    pub(super) async fn verify(&mut self, t: &Task, cues: &[Cue]) -> Option<Alignment> {
        let starts = self.additional(japanese::windows(cues, t.duration), t.duration);
        if !starts.is_empty() {
            let (model, architecture) = multilingual_model().await?;
            for start in starts {
                if !t.valid() || !t.auto_enabled() {
                    return None;
                }
                self.attempted.push(start);
                if let Some(clip) = recognize(t, start, &model, architecture, Mode::Japanese).await
                {
                    self.clips.push(clip);
                }
            }
            self.clips.sort_by_key(|clip| clip.start);
        }
        Some(japanese::compare(cues, t.duration, &self.clips))
    }
}

// The DTW attention heads are model-specific. Check the local GGML header
// (vocabulary and audio/text layer counts), even for renamed or quantized files.
async fn preset(model: &str) -> Option<&'static str> {
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(model)
        .await
        .ok()?;
    if !file.metadata().await.ok()?.is_file() {
        return None;
    }
    let mut header = [0u8; 40];
    file.read_exact(&mut header).await.ok()?;
    let fields = header.as_chunks::<4>().0;
    let field = |i: usize| u32::from_le_bytes(fields[i]);
    if field(0) != 0x67676d6c {
        return None;
    }
    match (field(1), field(5), field(9)) {
        (51864, 4, 4) => Some("tiny.en"),
        (51864, 6, 6) => Some("base.en"),
        (51864, 12, 12) => Some("small.en"),
        (51864, 24, 24) => Some("medium.en"),
        (51865, 4, 4) => Some("tiny"),
        (51865, 6, 6) => Some("base"),
        (51865, 12, 12) => Some("small"),
        (51865, 24, 24) => Some("medium"),
        (51866, 32, 32) => Some("large.v3"),
        (51866, 32, 4) => Some("large.v3.turbo"),
        // Large v1 and v2 share this header but require different heads.
        _ => None,
    }
}

async fn success(cmd: &mut Command) -> Option<()> {
    let _guard = resources::background_child(true).await;
    timeout(Duration::from_secs(90), cmd.status())
        .await
        .ok()?
        .ok()?
        .success()
        .then_some(())
}

async fn recognize(
    t: &Task,
    start: u32,
    model: &str,
    architecture: &str,
    mode: Mode,
) -> Option<Clip> {
    if !t.valid() {
        return None;
    }
    let tmp = tempfile::tempdir_in(db::data().canonicalize().ok()?).ok()?;
    let wav = tmp.path().join("clip.wav");
    let base = tmp.path().join("words");
    success(audio(&t.path, start, SECONDS, 16000).arg(&wav)).await?;
    if !t.valid() {
        return None;
    }
    // whisper.cpp disables DTW when flash attention is active. Never use the
    // approximate segment timestamps as a substitute for an absent t_dtw.
    success(
        tool("whisper-cli")
            .args([
                "-m",
                model,
                "-t",
                "2",
                "-l",
                if mode == Mode::Japanese { "ja" } else { "auto" },
                "-ojf",
                "-dtw",
                architecture,
                "-nf",
                "-nfa",
                "-of",
            ])
            .arg(&base)
            .arg("-f")
            .arg(wav),
    )
    .await?;
    let json = providers::local(&base.with_extension("json")).await.ok()?;
    let words = match mode {
        Mode::Words => words(&json)?,
        Mode::Japanese => japanese_words(&json)?,
        Mode::Chinese => chinese_words(&json)?,
    };
    Some(Clip { start, words })
}

#[derive(Deserialize)]
struct Transcript {
    result: Option<Detection>,
    transcription: Vec<Segment>,
}

#[derive(Deserialize)]
struct Detection {
    language: Option<String>,
}

#[derive(Deserialize)]
struct Segment {
    tokens: Vec<Token>,
}

#[derive(Deserialize)]
struct Token {
    text: String,
    id: u32,
    p: f64,
    t_dtw: f64,
}

pub(super) fn words(bytes: &[u8]) -> Option<Vec<Word>> {
    token_words(bytes, Mode::Words)
}

pub(super) fn japanese_words(bytes: &[u8]) -> Option<Vec<Word>> {
    // The tokenizer can split a multibyte character between two token
    // records. Discard undecodable fragments, never infer their onset.
    token_words(String::from_utf8_lossy(bytes).as_bytes(), Mode::Japanese)
}

pub(super) fn chinese_words(bytes: &[u8]) -> Option<Vec<Word>> {
    token_words(String::from_utf8_lossy(bytes).as_bytes(), Mode::Chinese)
}

fn token_words(bytes: &[u8], mode: Mode) -> Option<Vec<Word>> {
    if bytes.len() > 512 * 1024 {
        return None;
    }
    let report: Transcript = serde_json::from_slice(bytes).ok()?;
    // The CLI's params.language is our request ("auto"). Only result.language
    // identifies the speech actually heard in this particular sample.
    if mode == Mode::Chinese && !matches!(report.result?.language.as_deref(), Some("zh" | "yue")) {
        return None;
    }
    let mut result: Vec<Word> = Vec::new();
    for segment in report.transcription {
        let mut continuing = false;
        for token in segment.tokens {
            if token.id >= 50256 {
                continue;
            }
            if !(0. ..=f64::from(SECONDS) * 100.).contains(&token.t_dtw)
                || !(0. ..=1.).contains(&token.p)
            {
                return None;
            }
            if mode != Mode::Words {
                continuing = false;
            }
            for letter in token.text.chars() {
                if mode != Mode::Words && letter == char::REPLACEMENT_CHARACTER {
                    if result.len() >= 512 {
                        return None;
                    }
                    result.push(Word {
                        text: String::new(),
                        onset: (token.t_dtw * 10.).round() as i64,
                        confidence: 0.,
                    });
                }
                if !letter.is_alphabetic() {
                    continuing = false;
                    continue;
                }
                if !continuing {
                    if result.len() >= 512 {
                        return None;
                    }
                    result.push(Word {
                        text: String::new(),
                        onset: (token.t_dtw * 10.).round() as i64,
                        confidence: token.p,
                    });
                }
                result.last_mut()?.text.extend(letter.to_lowercase());
                continuing = true;
            }
        }
    }
    if mode == Mode::Chinese {
        for word in &mut result {
            if word.text.chars().all(|c| ('一'..='龯').contains(&c)) {
                word.text = captions::simplified(&word.text, false);
            } else {
                // Keep a gap between unrelated phrases on either side.
                word.text.clear();
                word.confidence = 0.;
            }
        }
    }
    Some(result)
}
