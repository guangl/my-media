//! Optional on-device word timestamps for otherwise inconclusive energy checks.
use super::{super::tool, audio};
use crate::{
    db, resources,
    subtitles::{Task, providers, setting},
};
use serde::Deserialize;
use std::time::Duration;
use subtitle_core::{
    Cue,
    timing::{
        Alignment,
        speech::{Clip, SECONDS, Script, Word},
    },
};
use tokio::{fs, io::AsyncReadExt, process::Command, time::timeout};

#[derive(Default)]
pub(super) struct Evidence {
    clips: Option<Vec<Clip>>,
}

impl Evidence {
    pub(super) async fn compare(&mut self, t: &Task, cues: &[Cue]) -> Option<Alignment> {
        let model = setting("MYMEDIA_WHISPER_MODEL")?;
        let script = Script::new(cues);
        if self.clips.is_none() {
            let starts = script.windows(t.duration)?;
            // A failed attempt must not spawn two new processes per candidate.
            self.clips = Some(Vec::new());
            let architecture = preset(&model).await?;
            let mut clips = Vec::new();
            for start in starts {
                clips.push(recognize(t, start, &model, architecture).await?);
            }
            self.clips = Some(clips);
        }
        let alignment = script.compare(self.clips.as_deref()?);
        (alignment != Alignment::Inconclusive).then_some(alignment)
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

async fn recognize(t: &Task, start: u32, model: &str, architecture: &str) -> Option<Clip> {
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
                "auto",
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
    Some(Clip {
        start,
        words: words(&json)?,
    })
}

#[derive(Deserialize)]
struct Transcript {
    transcription: Vec<Segment>,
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
    if bytes.len() > 512 * 1024 {
        return None;
    }
    let report: Transcript = serde_json::from_slice(bytes).ok()?;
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
            for letter in token.text.chars() {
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
    Some(result)
}
