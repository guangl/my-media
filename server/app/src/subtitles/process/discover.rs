//! Automatic public lookup. Keep the first verified translation fallback while
//! giving each provider a chance to return a track in the library language.
use super::{
    local::Track,
    resolve::{skipped, validate},
    timing::Inspector,
};
use crate::{
    db, library,
    media::subtitle_text,
    subtitles::{Task, archive, opensubtitles, setting, shooter},
};
use std::path::Path;
use subtitle_core::{Cue, Work};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Provider {
    OpenSubtitles,
    Shooter,
    Archive,
}

// Without translation, a native subtitle can still be worth waiting for.
// With a verified fallback, check for native tracks without delaying it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scope {
    TargetOnly,
    IncludeForeign,
    HaveFallback,
}

pub(super) fn enabled(setting: Option<&str>, subscribed: bool, intake: bool) -> bool {
    match setting {
        Some("1") => true,
        None => subscribed && intake,
        _ => false,
    }
}

pub(super) fn providers(t: &Task, auto: bool, key: bool) -> Vec<Provider> {
    if t.private_media() || t.review {
        return Vec::new();
    }
    let mut out = Vec::new();
    if key {
        out.push(Provider::OpenSubtitles);
    }
    if auto
        && matches!(
            t.kind.as_str(),
            "movie" | "series" | "anime" | "documentary"
        )
    {
        out.push(Provider::Shooter);
        out.push(Provider::Archive);
    }
    out
}

enum Search {
    OpenSubtitles(opensubtitles::Search),
    Shooter(shooter::Search),
    Archive(archive::Search),
}

struct Candidate {
    label: String,
    matched: bool,
    cues: Vec<Cue>,
    source: String,
}

impl Provider {
    fn stage(self) -> &'static str {
        match self {
            Self::OpenSubtitles => "查找 OpenSubtitles 指纹字幕",
            Self::Shooter => "按影片指纹查找射手字幕",
            Self::Archive => "按片名、年份与集号查找档案字幕",
        }
    }

    async fn search(self, pool: &db::Db, t: &Task, scope: Scope) -> Work<Option<Search>> {
        let foreign = scope == Scope::IncludeForeign;
        Ok(match self {
            Self::OpenSubtitles => {
                opensubtitles::Search::new(Path::new(&t.path), &t.language, foreign)
                    .await?
                    .map(Search::OpenSubtitles)
            }
            Self::Shooter => shooter::Search::new(t, foreign).await?.map(Search::Shooter),
            Self::Archive => archive::Search::new(pool, t, foreign, scope != Scope::HaveFallback)
                .await?
                .map(Search::Archive),
        })
    }
}

impl Search {
    async fn next(&mut self, t: &Task) -> Option<Work<Candidate>> {
        Some(match self {
            Self::OpenSubtitles(search) => search.next().await?.map(|(c, cues)| Candidate {
                label: c.label,
                matched: c.matched,
                cues,
                source: "OpenSubtitles 指纹匹配字幕".into(),
            }),
            Self::Shooter(search) => search.next(t).await?.map(|(c, cues)| Candidate {
                label: c.label.into(),
                matched: c.matched,
                cues,
                source: "射手指纹匹配字幕".into(),
            }),
            Self::Archive(search) => search.next(t).await?.map(|(c, cues)| Candidate {
                label: c.label.into(),
                matched: c.matched,
                cues,
                source: format!("档案字幕 {}", c.source),
            }),
        })
    }
}

pub(super) fn dialogue(cues: &[Cue], label: &str) -> bool {
    subtitle_text::dialogue(cues, label, true)
}

// A title-only match cannot use the leniency allowed for a local sidecar or
// exact file hash. Skip trailers, sparse samples and single-scene transcripts.
pub(super) fn distributed(cues: &[Cue], duration: f64) -> bool {
    if !duration.is_finite() || !(90.0..=21_600.0).contains(&duration) {
        return false;
    }
    let needed = (duration / 360.).ceil().clamp(2., 10.) as usize;
    let mut thirds = [0usize; 3];
    let mut previous = None;
    for cue in cues {
        if cue.start < 0 || cue.end <= cue.start || cue.end as f64 > duration * 1000. {
            return false;
        }
        if previous.is_some_and(|last| cue.start < last + 500)
            || !cue.text.chars().any(char::is_alphabetic)
        {
            continue;
        }
        let slot = (cue.start as f64 * 3. / (duration * 1000.)) as usize;
        thirds[slot.min(2)] += 1;
        previous = Some(cue.start);
    }
    thirds.into_iter().all(|count| count >= needed)
}

pub(super) async fn find(
    pool: &db::Db,
    t: &Task,
    mut scope: Scope,
    inspector: &mut Inspector,
) -> Work<Option<(Track, String)>> {
    let auto = enabled(
        setting("MYMEDIA_AUTO_SUBTITLE_SOURCES").as_deref(),
        setting("MYMEDIA_SUBSCRIPTIONS_URL").is_some()
            && setting("MYMEDIA_SUBSCRIPTIONS_TOKEN").is_some(),
        t.auto_fill && !t.private_media() && library::subscription_root(Path::new(&t.root)),
    );
    let mut fallback = None;
    for provider in providers(t, auto, setting("MYMEDIA_OPENSUBTITLES_API_KEY").is_some()) {
        t.stage(pool, provider.stage()).await?;
        let mut search = match provider.search(pool, t, scope).await {
            Ok(Some(search)) => search,
            Ok(None) => continue,
            Err(reason) => {
                skipped(inspector, reason);
                continue;
            }
        };
        loop {
            t.stage(pool, "下载字幕并核对语言和时间轴").await?;
            let candidate = match search.next(t).await {
                Some(Ok(c)) => c,
                Some(Err(reason)) => {
                    skipped(inspector, reason);
                    continue;
                }
                None => break,
            };
            let by_title = matches!(provider, Provider::Archive);
            if !candidate.matched && scope != Scope::IncludeForeign {
                continue;
            }
            if by_title && !distributed(&candidate.cues, t.duration) {
                inspector.reject_candidate();
                continue;
            }
            let Some(track) = validate(
                t,
                &candidate.label,
                candidate.matched,
                candidate.cues,
                inspector,
                by_title,
            )
            .await?
            else {
                continue;
            };
            if let Search::Archive(archive) = &search {
                archive.select(t);
            }
            if track.matched {
                return Ok(Some((track, candidate.source)));
            }
            // Searches order target languages before foreign languages.
            fallback = Some((track, format!("外语字幕下载翻译 · {}", candidate.source)));
            scope = Scope::HaveFallback;
            break;
        }
    }
    Ok(fallback)
}
