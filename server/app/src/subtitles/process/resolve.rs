//! Match and verify a candidate before spending a translation request on it.
use super::{
    local::{self, Track},
    timing, transcribe, translation,
};
use crate::{
    db, library,
    media::{captions, language, subtitle_text},
    subtitles::{Task, opensubtitles, providers},
};
use std::path::Path;
use subtitle_core::{self as srt, Work};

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

async fn lookup(
    t: &Task,
    label: &str,
    target: bool,
    search: &mut providers::Search,
    inspector: &mut timing::Inspector,
) -> Work<Option<Track>> {
    if !t.valid() {
        return Err("文件已变化");
    }
    let cues = match search.find(Path::new(&t.path), label).await {
        Ok(Some(cues)) => cues,
        Err(message) => {
            tracing::warn!(language = label, message, "subtitle lookup failed");
            return Ok(None);
        }
        _ => return Ok(None),
    };
    let Some(check) = inspector.inspect(t, &cues).await? else {
        return Ok(None);
    };
    let matched = subtitle_text::matches(&cues, &t.language, target);
    if target && !matched {
        return Ok(None);
    }
    Ok(Some(Track {
        cues,
        check,
        matched,
    }))
}

async fn resolve(pool: &db::Db, t: &Task) -> Work<(Track, &'static str)> {
    let mut inspector = timing::Inspector::default();
    t.stage(pool, "核对本地字幕、内封轨和时间轴").await?;
    let local = match local::find(t, &mut inspector).await? {
        Some(track) if track.matched => return Ok((track, "匹配本地字幕")),
        other => other,
    };
    t.stage(pool, "查找媒体库语言字幕").await?;
    let mut search = providers::Search::new(!t.private);
    let labels = target_labels(&t.language);
    for label in &labels {
        if let Some(track) = lookup(t, label, true, &mut search, &mut inspector).await? {
            return Ok((track, "匹配同名字幕"));
        }
    }
    let path = Path::new(&t.path);
    if !t.private {
        if !t.valid() {
            return Err("文件已变化");
        }
        match opensubtitles::download(path, &t.language, local.is_none()).await {
            Ok(Some((cues, label))) => {
                if let Some(check) = inspector.inspect(t, &cues).await? {
                    let matched = subtitle_text::matches(&cues, &t.language, label);
                    if matched || local.is_none() {
                        return Ok((
                            Track {
                                cues,
                                check,
                                matched,
                            },
                            if matched {
                                "指纹匹配字幕"
                            } else {
                                "外语字幕下载翻译"
                            },
                        ));
                    }
                }
            }
            Err(message) => tracing::warn!(message, "subtitle provider unavailable"),
            _ => {}
        }
    }
    if let Some(track) = local {
        return Ok((track, "字幕翻译"));
    }
    t.stage(pool, "查找可翻译的字幕").await?;
    for label in [
        "ja", "en", "ko", "fr", "es", "de", "zh", "it", "pt", "ru", "th", "hi",
    ] {
        if !labels.contains(&label)
            && let Some(track) = lookup(t, label, false, &mut search, &mut inspector).await?
        {
            return Ok((track, "外语字幕下载翻译"));
        }
    }
    if inspector.rejected() && crate::subtitles::setting("MYMEDIA_WHISPER_MODEL").is_none() {
        return Err("候选字幕与视频时间不符，未写入。可配置本地 Whisper 转写");
    }
    t.stage(pool, "本地音轨转写").await?;
    let cues = transcribe(path).await?;
    let check = timing::native(&cues, t.duration).ok_or("转写字幕时间超出视频范围")?;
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

pub(super) async fn produce(pool: &db::Db, t: &Task) -> Work<(String, String)> {
    let (mut track, source) = resolve(pool, t).await?;
    let mut reviewed = false;
    if !track.matched {
        if t.private && !library::private_auto_captions(&t.root) {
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
