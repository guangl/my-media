//! Chinese title matches need independent, affirmative speech evidence.
use super::{Mode, multilingual_model, recognize};
use crate::{
    media::{captions, subtitle_text},
    subtitles::Task,
};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};
use subtitle_core::{
    Cue,
    timing::{
        Alignment,
        speech::{Clip, chinese},
    },
};
use tokio::time::timeout;

// Shared across all candidates for this file, including failed decodes.
const BUDGET: Duration = Duration::from_secs(120);

#[derive(Default)]
pub(in crate::subtitles::process::timing) struct Chinese {
    version: String,
    attempted: Vec<u32>,
    clips: Vec<Clip>,
    spent: Duration,
}

fn available(t: &Task) -> bool {
    !t.private_media() && !t.review && t.valid() && (!t.auto_fill || t.auto_enabled())
}

// Compare a simplified copy. The original SRT, including its script, style
// and timing, remains untouched. Repeated lines such as credits do not vote.
fn script(cues: &[Cue]) -> Vec<Cue> {
    let mut lines: Vec<_> = cues
        .iter()
        .map(|cue| Cue {
            start: cue.start,
            end: cue.end,
            text: captions::simplified(&cue.text, false)
                .chars()
                .filter(|c| ('一'..='龯').contains(c))
                .collect(),
        })
        .collect();
    let mut seen = HashSet::new();
    let mut repeated = HashSet::new();
    for cue in &lines {
        if !seen.insert(&cue.text) {
            repeated.insert(cue.text.clone());
        }
    }
    for cue in &mut lines {
        if repeated.contains(&cue.text) {
            cue.text.clear();
        }
    }
    lines
}

impl Chinese {
    pub(in crate::subtitles::process::timing) async fn verify(
        &mut self,
        t: &Task,
        cues: &[Cue],
    ) -> Option<Alignment> {
        if (!self.version.is_empty() && self.version != t.version)
            || !available(t)
            || !subtitle_text::matches(cues, "zh", false)
        {
            return None;
        }
        if self.clips.is_empty() && chinese::windows(cues, t.duration).is_empty() {
            return Some(Alignment::Inconclusive);
        }
        let lines = script(cues);
        let mut starts = chinese::windows(&lines, t.duration);
        if starts.is_empty() {
            // A shifted track may push dialogue outside the sampling windows.
            // Existing observations may still veto it, but never approve it.
            if !self.clips.is_empty()
                && chinese::compare(&lines, t.duration, &self.clips) == Alignment::Conflict
            {
                return Some(Alignment::Conflict);
            }
            return Some(Alignment::Inconclusive);
        }
        self.version.clone_from(&t.version);
        starts.retain(|s| !self.attempted.contains(s));
        starts.truncate(chinese::ATTEMPTS.saturating_sub(self.attempted.len()));
        if !starts.is_empty() && self.spent < BUDGET {
            let started = Instant::now();
            let result = timeout(BUDGET - self.spent, self.collect(t, starts)).await;
            self.spent += started.elapsed();
            result.ok()??;
        }
        available(t).then(|| chinese::compare(&lines, t.duration, &self.clips))
    }

    async fn collect(&mut self, t: &Task, starts: Vec<u32>) -> Option<()> {
        let (model, architecture) = multilingual_model().await?;
        for start in starts {
            if !available(t) {
                return None;
            }
            self.attempted.push(start);
            if let Some(clip) = recognize(t, start, &model, architecture, Mode::Chinese).await {
                self.clips.push(clip);
            }
        }
        self.clips.sort_by_key(|clip| clip.start);
        Some(())
    }
}
