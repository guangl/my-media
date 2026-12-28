//! A language label is a hint. Check the text as well, including untagged
//! sidecars and speech recognition output. Do not classify names or HTML alone.
use crate::media::language;
use regex::Regex;
use std::{borrow::Cow, sync::LazyLock};
use subtitle_core::Cue;

// Formatting, speaker directions and sound effects do not identify the
// language of the spoken lines. Keep any dialogue following an annotation.
fn spoken(text: &str) -> Cow<'_, str> {
    static ANNOTATION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\{\\[^}]*\}|<[^>]*>|\[[^\]]*\]|【[^】]*】|\([^)]*\)|（[^）]*）").unwrap()
    });
    ANNOTATION.replace_all(text, " ")
}

fn sample(cues: &[Cue]) -> String {
    let mut sample = String::new();
    // Let the middle and the ending contribute even on long releases.
    for part in cues.chunks(cues.len().div_ceil(3).max(1)) {
        let start = sample.len();
        for cue in part {
            sample.push_str(&spoken(&cue.text));
            sample.push(' ');
            if sample.len() - start >= 16_384 / 3 {
                break;
            }
        }
    }
    sample
}

// A credit in the requested language cannot qualify a whole foreign track.
// Retain the public providers' threshold in each independent portion.
fn distributed(cues: &[Cue], tag: &str) -> bool {
    let script = match tag {
        "zh" | "zh-Hant" => '㐀'..='鿿',
        "ja" => 'ぁ'..='ヿ',
        "ko" => '가'..='힣',
        _ => return true,
    };
    cues.chunks(cues.len().div_ceil(3).max(1)).all(|part| {
        let needed = part.len().div_ceil(3);
        part.iter()
            .filter(|cue| spoken(&cue.text).chars().any(|c| script.contains(&c)))
            .take(needed)
            .count()
            == needed
    })
}

fn reliable(text: &str) -> Option<&'static str> {
    let info = whatlang::detect(text)?;
    if !info.is_reliable() {
        return None;
    }
    isolang::Language::from_639_3(info.lang().code())?.to_639_1()
}

/// An unlabelled sidecar can be moved only when its dialogue identifies a
/// supported language. Keep the original threshold for Chinese subtitles.
pub(crate) fn detected(cues: &[Cue]) -> Option<&'static str> {
    let text = sample(cues);
    let han = text.chars().filter(|c| ('㐀'..='鿿').contains(c)).count();
    if han >= 20 && !text.chars().any(|c| ('ぁ'..='ヿ').contains(&c)) && distributed(cues, "zh") {
        return Some("zh");
    }
    if text.chars().filter(|c| c.is_alphabetic()).take(48).count() < 48 {
        return None;
    }
    // A statistical guess must not bypass the script checks above.
    reliable(&text).filter(|tag| {
        !language::tag(tag).is_empty() && !language::chinese(tag) && distributed(cues, tag)
    })
}

pub(crate) fn dialogue(cues: &[Cue], locale: &str, labelled: bool) -> bool {
    let tag = language::tag(locale);
    if !labelled && language::chinese(tag) {
        // Short titles written solely in kanji are ambiguous without a label.
        return detected(cues) == Some("zh");
    }
    matches(cues, tag, labelled) && distributed(cues, tag)
}

pub(crate) fn matches(cues: &[Cue], locale: &str, labelled: bool) -> bool {
    let tag = language::tag(locale);
    let sample = sample(cues);
    let count = |range: std::ops::RangeInclusive<char>| {
        sample.chars().filter(|c| range.contains(c)).count()
    };
    let han = count('㐀'..='鿿');
    let kana = count('ぁ'..='ヿ');
    let latin = sample.chars().filter(char::is_ascii_alphabetic).count();
    match tag {
        "" => false,
        "zh" | "zh-Hant" => han > 0 && (kana == 0 || han >= 3 * kana) && (labelled || han >= 4),
        "ja" => kana > 0 || (labelled && han > 0),
        "ko" => count('가'..='힣') > 0,
        "hi" => count('ऀ'..='ॿ') > 0,
        "th" => count('ก'..='๛') > 0,
        "ru" => count('Ѐ'..='ӿ') > 0,
        _ => {
            if latin == 0 || han + kana > latin {
                return false;
            }
            if latin >= 48
                && let Some(lang) = reliable(&sample)
            {
                return lang == tag;
            }
            labelled
        }
    }
}
