//! Run the on-device recognizer with the selected model and sample window.
use super::{super::tool, audio};
use crate::{
    infrastructure::{db, resources},
    subtitles::{Task, setting},
};
use std::time::Duration;
use subtitle_core::{
    providers,
    timing::{
        review::{
            Mode,
            whisper::{chinese_words, japanese_words, preset, words},
        },
        speech::{Clip, SECONDS},
    },
};
use tokio::{fs, io::AsyncReadExt, process::Command, time::timeout};

pub(super) async fn model(multilingual: bool) -> Option<(String, &'static str)> {
    let model = setting("MYMEDIA_WHISPER_MODEL")?;
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(&model)
        .await
        .ok()?;
    if !file.metadata().await.ok()?.is_file() {
        return None;
    }
    let mut header = [0u8; 40];
    file.read_exact(&mut header).await.ok()?;
    Some((model, preset(&header, multilingual)?))
}

pub(super) async fn available() -> bool {
    if model(true).await.is_none() {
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

async fn success(cmd: &mut Command) -> Option<()> {
    timeout(Duration::from_secs(90), cmd.status())
        .await
        .ok()?
        .ok()?
        .success()
        .then_some(())
}

pub(super) async fn recognize(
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
    {
        let _guard = resources::background_child(true).await;
        success(audio(&t.path, start, SECONDS, 16000).arg(&wav)).await?;
    }
    if !t.valid() {
        return None;
    }
    // whisper.cpp disables DTW when flash attention is active. Never use the
    // approximate segment timestamps as a substitute for an absent t_dtw.
    let _guard = resources::background_child(true).await;
    success(
        tool("whisper-cli")
            .args([
                "-m",
                model,
                "-t",
                &resources::whisper_threads(),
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
    drop(_guard);
    let json = providers::local(&base.with_extension("json")).await.ok()?;
    let words = match mode {
        Mode::Words => words(&json)?,
        Mode::Japanese => japanese_words(&json)?,
        Mode::Chinese => chinese_words(&json)?,
    };
    Some(Clip { start, words })
}
