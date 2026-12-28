//! Match and verify a candidate before spending a translation request on it.
use super::{
    local::{self, Track},
    timing, transcribe, translation,
};
use crate::{
    db, library,
    media::{captions, language, subtitle_text},
    subtitles::{Task, opensubtitles, providers, setting, subtitlecat},
};
use std::path::Path;
use subtitle_core::{self as srt, Cue, Work};

fn private(t: &Task) -> bool {
    t.private
        || Path::new(&t.path)
            .iter()
            .any(|part| part == ".private-video")
}

fn target_labels(locale: &str) -> Vec<&str> {
    let tag = language::tag(locale);
    let target = providers::target_language(locale);
    let mut labels = vec![tag];
    if tag != target {
        labels.push(target);
    }
    if language::chinese(locale) {
        for alias in ["zh", "zh-Hans", "zh-CN", "zh-Hant", "zh-TW", "zh-HK"] {
            if !labels.contains(&alias) {
                labels.push(alias);
            }
        }
    }
    labels
}

// A bad label, broken SRT or wrong edition rejects this candidate, never a
// different provider. A stale task or broken audio sampler still stops the job.
async fn validate(
    t: &Task,
    label: &str,
    target: bool,
    cues: Vec<Cue>,
    inspector: &mut timing::Inspector,
) -> Work<Option<Track>> {
    if !subtitle_text::matches(&cues, label, true) {
        inspector.reject_candidate();
        return Ok(None);
    }
    let Some(check) = inspector.inspect(t, &cues).await? else {
        return Ok(None);
    };
    let matched = subtitle_text::matches(&cues, &t.language, target);
    if target && !matched {
        inspector.reject_candidate();
        return Ok(None);
    }
    Ok(Some(Track {
        cues,
        check,
        matched,
    }))
}

fn skipped(inspector: &mut timing::Inspector, message: &'static str) {
    if message != providers::UNAVAILABLE {
        inspector.reject_candidate();
    }
    tracing::warn!(
        message,
        "skipping unavailable or invalid subtitle candidate"
    );
}

async fn named(
    pool: &db::Db,
    t: &Task,
    labels: &[&str],
    target: bool,
    sources: &mut [providers::Source],
    inspector: &mut timing::Inspector,
) -> Work<Option<Track>> {
    let path = Path::new(&t.path);
    // Try all local aliases before sending a basename outside the library.
    for source in sources {
        for label in labels {
            if !source.available() {
                break;
            }
            if !t.valid() {
                return Err("文件已变化");
            }
            if source.remote() {
                t.stage(pool, "下载并验收同名字幕").await?;
            }
            match source.read(path, label).await {
                Ok(Some(cues)) => {
                    if let Some(track) = validate(t, label, target, cues, inspector).await? {
                        return Ok(Some(track));
                    }
                }
                Ok(None) => {}
                Err(message) => skipped(inspector, message),
            }
        }
    }
    Ok(None)
}

async fn fingerprint(
    pool: &db::Db,
    t: &Task,
    allow_foreign: bool,
    inspector: &mut timing::Inspector,
) -> Work<Option<Track>> {
    if private(t) || setting("MYMEDIA_OPENSUBTITLES_API_KEY").is_none() {
        return Ok(None);
    }
    t.stage(pool, "查找指纹匹配字幕").await?;
    let mut search =
        match opensubtitles::Search::new(Path::new(&t.path), &t.language, allow_foreign).await {
            Ok(Some(search)) => search,
            Ok(None) => return Ok(None),
            Err(message) => {
                skipped(inspector, message);
                return Ok(None);
            }
        };
    loop {
        t.stage(pool, "下载并验收指纹匹配字幕").await?;
        match search.next().await {
            Some(Ok((choice, cues))) => {
                if let Some(track) =
                    validate(t, &choice.label, choice.matched, cues, inspector).await?
                {
                    return Ok(Some(track));
                }
            }
            Some(Err(message)) => skipped(inspector, message),
            None => return Ok(None),
        }
    }
}

async fn private_release(
    pool: &db::Db,
    t: &Task,
    inspector: &mut timing::Inspector,
) -> Work<Option<Track>> {
    if !subtitlecat::opt_in(t) || !timing::can_verify_japanese().await {
        return Ok(None);
    }
    t.stage(pool, "按番号查找并核对字幕").await?;
    let mut search = match subtitlecat::Search::new(t).await {
        Ok(Some(search)) => search,
        Ok(None) => return Ok(None),
        Err(reason) => {
            skipped(inspector, reason);
            return Ok(None);
        }
    };
    let mut fallback = None;
    let mut checked = 0;
    while search.has_next() {
        t.stage(pool, "下载并验收备选字幕").await?;
        checked += 1;
        let edition = match search.next(t).await {
            Ok(candidate) => candidate,
            Err(reason) => {
                skipped(inspector, reason);
                continue;
            }
        };
        t.stage(pool, "读取同版日语字幕").await?;
        let original = match search.original(t, &edition).await {
            Ok(original) => original,
            Err(reason) => {
                skipped(inspector, reason);
                continue;
            }
        };
        t.stage(pool, "核对日语字幕与多段原声").await?;
        let Some(check) = inspector.japanese(t, &original).await? else {
            tracing::info!(checked, "字幕与原声未确认匹配，继续查找其他版本");
            continue;
        };
        t.stage(pool, "核对同版目标语言字幕").await?;
        let localized = search.localized(t, edition, &original).await;
        let matched = localized.is_some() || language::tag(&t.language) == "ja";
        let cues = localized.unwrap_or(original);
        let track = Track {
            cues,
            check,
            matched,
        };
        if matched {
            tracing::info!(checked, "已核对原声并选中目标语言字幕");
            return Ok(Some(track));
        }
        if fallback.is_none() {
            fallback = Some(track);
        }
    }
    Ok(fallback)
}

async fn resolve(
    pool: &db::Db,
    t: &Task,
    inspector: &mut timing::Inspector,
) -> Work<(Track, &'static str)> {
    // A rejected arrival already came from the local/archived inventory.
    // Never treat its normalized import as a second, independent source.
    let local = if t.timing_source.is_some() {
        None
    } else {
        t.stage(pool, "核对本地字幕、内封轨和时间轴").await?;
        match local::find(t, inspector).await? {
            Some(track) if track.matched => return Ok((track, "匹配本地字幕")),
            other => other,
        }
    };
    t.stage(pool, "查找媒体库语言字幕").await?;
    let mut sources = providers::named_sources(!private(t));
    let labels = target_labels(&t.language);
    if let Some(track) = named(pool, t, &labels, true, &mut sources, inspector).await? {
        return Ok((track, "匹配同名字幕"));
    }
    if let Some(track) = private_release(pool, t, inspector).await? {
        let source = if track.matched {
            "按番号下载匹配字幕"
        } else {
            "按番号下载日语字幕并翻译"
        };
        return Ok((track, source));
    }
    if let Some(track) = fingerprint(pool, t, local.is_none(), inspector).await? {
        let source = if track.matched {
            "指纹匹配字幕"
        } else {
            "外语字幕下载翻译"
        };
        return Ok((track, source));
    }
    if let Some(track) = local {
        return Ok((track, "字幕翻译"));
    }
    t.stage(pool, "查找可翻译的字幕").await?;
    let foreign: Vec<_> = [
        "ja", "en", "ko", "fr", "es", "de", "zh", "it", "pt", "ru", "th", "hi",
    ]
    .into_iter()
    .filter(|label| !labels.contains(label))
    .collect();
    if let Some(track) = named(pool, t, &foreign, false, &mut sources, inspector).await? {
        return Ok((track, "外语字幕下载翻译"));
    }
    if setting("MYMEDIA_WHISPER_MODEL").is_none() {
        return Err(if inspector.rejected() {
            providers::REJECTED
        } else {
            providers::UNAVAILABLE
        });
    }
    t.stage(pool, "本地音轨转写").await?;
    let cues = match transcribe(Path::new(&t.path)).await {
        Err(reason) if t.auto_fill => {
            tracing::warn!(reason, "本地转写未完成，保留自动查找字幕的任务");
            return Err(if inspector.rejected() {
                providers::REJECTED
            } else {
                providers::TRANSCRIPTION_FAILED
            });
        }
        result => result?,
    };
    let check = timing::native(&cues, t.duration).ok_or(if t.auto_fill {
        providers::REJECTED
    } else {
        "转写字幕时间超出视频范围"
    })?;
    let matched = subtitle_text::matches(&cues, &t.language, false);
    Ok((
        Track {
            cues,
            check,
            matched,
        },
        if matched {
            "本地转写"
        } else {
            "转写翻译"
        },
    ))
}

pub(super) async fn produce(
    pool: &db::Db,
    t: &Task,
    inspector: &mut timing::Inspector,
) -> Work<(String, String)> {
    let (mut track, source) = resolve(pool, t, inspector).await?;
    let mut reviewed = false;
    if !track.matched {
        if private(t) && !library::private_auto_captions(&t.root) {
            return Err("私密库未启用台词翻译，已保留原文件");
        }
        reviewed = translation::translate(pool, t, &mut track.cues).await?;
    }
    t.stage(pool, "核对字幕语言、格式和时间轴").await?;
    if !subtitle_text::matches(&track.cues, &t.language, true) {
        return Err("字幕与媒体库语言不符，未写入");
    }
    let offset = track.check.offset;
    let content = srt::render_text(&track.cues, t.duration, offset)?;
    let content = captions::localized(&content, false, &t.language);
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
