//! Match and verify a candidate before spending a translation request on it.
use super::{
    discover,
    local::{self, Track},
    render, repetition, timing,
    transcription::transcribe,
    translation,
};
use crate::{
    infrastructure::db,
    infrastructure::translation_client::Endpoint,
    library,
    media::captions,
    subtitles::{STALE, Task, setting},
};
use subtitle_core::providers;
pub(super) use subtitle_core::timing::review::Translation;

use subtitle_core::timing::review::{Inspector, Resolution, Sources};
use subtitle_core::{Cue, Work};

pub(super) fn translation_policy(task: &Task) -> Translation {
    Translation::new(
        task.auto_fill
            .then(Endpoint::try_shared)
            .and_then(Result::err),
    )
}

// A bad label, broken SRT or wrong edition rejects this candidate, never a
// different provider. A stale task or broken audio sampler still stops the job.
pub(super) async fn validate(
    t: &Task,
    label: &str,
    target: bool,
    cues: Vec<Cue>,
    inspector: &mut timing::Inspector,
    by_title: bool,
) -> Work<Option<Track>> {
    let check = inspector
        .validate(t, label, target, &cues, by_title)
        .await?;
    let Some(check) = check else {
        return Ok(None);
    };
    Ok(Some(Track {
        cues,
        check,
        matched: target,
    }))
}

pub(super) fn skipped(inspector: &mut timing::Inspector, message: &'static str) {
    inspector.skipped(message);
    tracing::warn!(
        message,
        "skipping unavailable or invalid subtitle candidate"
    );
}

struct LibrarySources<'a> {
    pool: &'a db::Db,
    task: &'a Task,
    inspector: &'a mut timing::Inspector,
    export_selected: bool,
    speech_loop: bool,
}
impl Sources for LibrarySources<'_> {
    fn inspector(&self) -> &Inspector {
        self.inspector
    }
    async fn local(&mut self, policy: &mut Translation) -> Work<Option<Track>> {
        self.task
            .stage(self.pool, "核对本地字幕、内封轨和时间轴")
            .await?;
        local::find(self.task, self.inspector, policy).await
    }
    async fn discover(
        &mut self,
        local: Option<Track>,
        policy: &mut Translation,
    ) -> Work<Option<(Track, String)>> {
        discover::find(
            self.pool,
            self.task,
            local,
            self.inspector,
            policy,
            &mut self.export_selected,
        )
        .await
    }
    async fn transcribe(&mut self) -> Work<Vec<Cue>> {
        self.task.stage(self.pool, "本地音轨转写").await?;
        let result = transcribe(self.pool, self.task).await;
        self.speech_loop = matches!(result, Err(repetition::SPEECH));
        result
    }
}

pub(super) async fn produce(
    pool: &db::Db,
    t: &Task,
    inspector: &mut timing::Inspector,
) -> Work<(String, String)> {
    let policy = Resolution {
        arrival: t.timing_source.is_some(),
        automatic: t.auto_fill,
        model: setting("MYMEDIA_WHISPER_MODEL").is_some(),
        duration: t.duration,
        language: &t.language,
        stale: STALE,
    };
    let mut sources = LibrarySources {
        pool,
        task: t,
        inspector,
        export_selected: false,
        speech_loop: false,
    };
    // Automatic resolution normally folds recognizer errors into a generic
    // tool failure. Keep this actionable diagnosis for the job history.
    let (mut track, source) = match policy.resolve(&mut sources, translation_policy(t)).await {
        Err(_) if sources.speech_loop => return Err(repetition::SPEECH),
        result => result?,
    };
    let mut reviewed = false;
    if track.needs_translation(t.private_media(), || {
        library::private_auto_captions(&t.root)
    })? {
        reviewed = translation::translate(pool, t, &mut track.cues).await?;
    }
    t.stage(pool, "核对字幕语言、格式和时间轴").await?;
    track.verify_language(&t.language)?;
    let offset = track.check.offset;
    let content = render::subtitle(t, &track.cues, offset).await?;
    let content = captions::localized(&content, false, &t.language);
    if sources.export_selected {
        discover::export_selected(t, &content).await?;
    }
    let review = if reviewed { " · 已复核译文" } else { "" };
    Ok((
        content,
        format!(
            "{source}{review} · {} · {} 条 · {} · 偏移 {offset} 毫秒",
            providers::target_language(&t.language),
            track.cues.len(),
            track.check.detail
        ),
    ))
}
