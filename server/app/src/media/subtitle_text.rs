//! A language label is a hint. Check the text as well, including untagged
//! sidecars and speech recognition output. Do not classify names or HTML alone.
use crate::media::language;
use regex::Regex;
use std::sync::LazyLock;
use subtitle_core::Cue;

fn sample(cues: &[Cue]) -> String {
    static MARKUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\\[^}]*\}|<[^>]*>").unwrap());
    let mut sample = String::new();
    for cue in cues {
        sample.push_str(&MARKUP.replace_all(&cue.text, " "));
        sample.push(' ');
        if sample.len() >= 16_384 {
            break;
        }
    }
    sample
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
    if han >= 20 && !text.chars().any(|c| ('ぁ'..='ヿ').contains(&c)) {
        return Some("zh");
    }
    if text.chars().filter(|c| c.is_alphabetic()).take(48).count() < 48 {
        return None;
    }
    reliable(&text).filter(|tag| !language::tag(tag).is_empty())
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
