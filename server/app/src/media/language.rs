//! Library locales select a subtitle language. Track tags can use either ISO form.
use media_probe_core::tracks::script_tag;
use std::borrow::Cow;

/// Only return known suffixes. A library's free-form value is never a path component.
pub(crate) fn tag(locale: &str) -> &'static str {
    let locale = locale.trim();
    // Region does not change the base language outside Chinese. Most callers
    // provide the same canonical library locale for hundreds of files.
    match locale {
        "zh-CN" | "zh-Hans" | "中文" | "简体中文" | "簡體中文" => return "zh",
        "zh-TW" | "zh-HK" | "zh-Hant" | "繁體中文" | "繁体中文" => return "zh-Hant",
        _ => {}
    }
    let locale = if locale.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(locale.to_ascii_lowercase())
    } else {
        Cow::Borrowed(locale)
    };
    let mut parts = locale.split(['-', '_']);
    let base = parts.next().unwrap_or_default();
    let mut script = None;
    let mut region = None;
    for part in parts {
        if part.len() == 4 && script.is_none() && region.is_none() && letters(part) {
            script = Some(part);
        } else if region.is_none() && part.len() == 2 && letters(part) {
            region = Some(part);
        } else {
            return "";
        }
    }
    match base {
        "zh" | "chi" | "zho" | "cmn" | "yue" | "chs" | "cht" => {
            if script == Some("hant")
                || script.is_none()
                    && (matches!(region, Some("tw" | "hk" | "mo")) || matches!(base, "cht" | "yue"))
            {
                "zh-Hant"
            } else {
                "zh"
            }
        }
        _ => foreign(base),
    }
}

fn letters(value: &str) -> bool {
    value.bytes().all(|b| b.is_ascii_lowercase())
}

pub(crate) fn chinese(locale: &str) -> bool {
    matches!(tag(locale), "zh" | "zh-Hant")
}

pub(crate) fn traditional(locale: &str) -> bool {
    tag(locale) == "zh-Hant"
}

fn foreign(word: &str) -> &'static str {
    match word {
        "en" | "eng" | "english" | "英文" | "英语" | "英語" => "en",
        "ja" | "jp" | "jap" | "jpn" | "japanese" | "日语" | "日語" | "日文" | "日本語" => {
            "ja"
        }
        "ko" | "kor" | "korean" | "韩语" | "韓語" | "韩文" | "한국어" => "ko",
        "fr" | "fra" | "fre" | "french" | "français" | "法语" => "fr",
        "de" | "deu" | "ger" | "german" | "deutsch" | "德语" => "de",
        "es" | "spa" | "spanish" | "español" | "西班牙语" => "es",
        "it" | "ita" | "italian" | "italiano" | "意大利语" => "it",
        "pt" | "por" | "pob" | "portuguese" | "português" | "葡萄牙语" => "pt",
        "ro" | "ron" | "rum" => "ro",
        "ru" | "rus" | "russian" | "русский" | "俄语" => "ru",
        "th" | "tha" | "thai" | "ไทย" | "泰语" => "th",
        "hi" | "hin" | "hindi" | "हिन्दी" | "印地语" => "hi",
        _ => "",
    }
}

/// Accept track labels or the part following the matching video stem. Managed
/// names may include a prefix. Chinese script conversion happens on publication.
pub(crate) fn matches(value: &str, locale: &str) -> bool {
    let target = tag(locale);
    if target.is_empty() {
        return false;
    }
    let value = if value.chars().any(char::is_uppercase) {
        Cow::Owned(value.to_lowercase())
    } else {
        Cow::Borrowed(value)
    };
    let value = value.as_ref();
    if matches!(target, "zh" | "zh-Hant") {
        return chinese_label(value)
            || ["中文", "简体", "簡體", "繁体", "繁體"]
                .iter()
                .any(|part| value.contains(part));
    }
    if target == "en"
        && ["中英", "简英", "簡英", "繁英"]
            .iter()
            .any(|s| value.contains(s))
        || target == "ja"
            && ["中日", "简日", "簡日", "繁日"]
                .iter()
                .any(|s| value.contains(s))
    {
        return true;
    }
    let words = value.split(|c: char| !c.is_alphanumeric());
    for word in words {
        if foreign(word) != target {
            continue;
        }
        // "It (2017).srt" is not an Italian subtitle. "HI" may indicate
        // hearing-impaired subtitles when appended to an explicit language.
        if matches!(word, "it" | "hi") {
            let label = value.trim_start_matches('.');
            if label == word
                || label.strip_prefix(word).is_some_and(|tail| {
                    tail.starts_with(['-', '_', ' ']) && !tail.starts_with(" (")
                })
                || label.rsplit_once('.').is_some_and(|(stem, _)| {
                    stem.rsplit('.').next() == Some(word)
                        && (word != "hi"
                            || !stem
                                .split('.')
                                .any(|part| !foreign(part).is_empty() && part != "hi"))
                })
            {
                return true;
            }
            continue;
        }
        return true;
    }
    false
}

pub(super) fn chinese_label(value: &str) -> bool {
    if script_tag(value).is_some() {
        return true;
    }
    let mut previous = "";
    for word in value
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        if (word == "gb" && !matches!(previous, "en" | "eng"))
            || matches!(
                word,
                "zh" | "zho"
                    | "chi"
                    | "cmn"
                    | "yue"
                    | "chs"
                    | "cht"
                    | "sc"
                    | "tc"
                    | "chinese"
                    | "big5"
                    | "简体"
                    | "簡體"
                    | "繁体"
                    | "繁體"
                    | "中文"
                    | "简中"
                    | "簡中"
                    | "繁中"
                    | "简体中文"
                    | "簡體中文"
                    | "繁体中文"
                    | "繁體中文"
                    | "中英"
                    | "中英双语"
                    | "中英雙語"
                    | "中英双语字幕"
                    | "中英雙語字幕"
                    | "中英双语特效字幕"
                    | "中英雙語特效字幕"
                    | "中英双语完整版"
                    | "中英雙語完整版"
                    | "中日"
                    | "中日双语"
                    | "中日雙語"
            )
        {
            return true;
        }
        previous = word;
    }
    false
}
