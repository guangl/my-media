use ferrous_opencc::{OpenCC, config::BuiltinConfig};
use pinyin::ToPinyin;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::LazyLock;
use wana_kana::{ConvertJapanese, IsJapaneseChar, Options};

#[derive(Serialize, Deserialize)]
pub(super) struct Text {
    pub(super) title: String,
    external: String,
    names: Vec<String>,
    other: String,
}

// Keep the original spelling alongside the folded form. In particular,
// OpenCC can choose different mappings in a phrase and in isolation.
pub(super) fn fold(input: &str) -> String {
    static T2S: LazyLock<OpenCC> = LazyLock::new(|| {
        OpenCC::from_config(BuiltinConfig::T2s).expect("embedded traditional Chinese dictionary")
    });
    if input.is_ascii() {
        return input.to_owned();
    }
    let simplified = T2S.convert(input);
    if simplified.chars().any(|ch| ch.is_kana()) {
        simplified.as_str().to_hiragana_with_opt(Options {
            pass_romaji: true,
            keep_prolonged_sound_mark: true,
            ..Options::default()
        })
    } else {
        simplified
    }
}

fn add_readings(names: &mut Vec<String>, name: &str) {
    let folded = fold(name);
    names.extend(readings(&folded));
    if name.chars().any(|ch| ch.is_kana()) {
        names.push(name.to_romaji().to_lowercase());
    }
    if folded != name {
        names.push(folded);
    }
}

fn readings(name: &str) -> [String; 2] {
    let mut full = String::new();
    let mut initials = String::new();
    for ch in name.chars() {
        if let Some(syllable) = ch.to_pinyin() {
            full.push_str(syllable.plain());
            initials.push(syllable.plain().as_bytes()[0] as char);
        } else if ch.is_alphanumeric() {
            full.push(ch);
            initials.push(ch);
        }
    }
    [full, initials]
}

// Index adjacent Unicode scalars, then verify the complete substring on the
// bounded candidate set. Repeated bigrams do not add scoring weight.
pub(super) fn grams(input: &str) -> BTreeSet<String> {
    input
        .chars()
        .zip(input.chars().skip(1))
        .map(|(a, b)| String::from_iter([a, b]))
        .collect()
}

// Declaration order is the default search priority.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Rank {
    Exact,
    Equivalent,
    TitlePrefix,
    NamePrefix,
    TitleFragment,
    NameFragment,
    Approximate,
    Metadata,
}

const MAX_TYPO_LENGTH: usize = 32;

// Restrict approximate matching to complete names. Path fragments, identifiers
// and short initials need literal matching, even when there are no other hits.
pub(super) fn allows_typo(input: &str) -> bool {
    let min = if input.is_ascii() { 5 } else { 3 };
    input.chars().count() <= MAX_TYPO_LENGTH
        && input.chars().filter(|c| c.is_alphabetic()).count() >= min
        && input.chars().all(|c| c.is_alphabetic() || c == ' ')
}

// The v3 index stores the default reading. Search it with the equivalent
// spelling, then verify the syllable boundary and the original character.
// Only expand one pronunciation per query, and never a bare syllable.
pub(super) fn alternate_prefix(query: &str) -> Option<(char, usize, String)> {
    if !query.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    [
        ('长', "chang"),
        ('重', "chong"),
        ('乐', "yue"),
        ('行', "hang"),
        ('曾', "zeng"),
        ('单', "shan"),
        ('朝', "zhao"),
        ('藏', "zang"),
    ]
    .into_iter()
    .find_map(|(ch, reading)| {
        let (head, tail) = query.split_once(reading)?;
        let primary = ch.to_pinyin()?.plain();
        (query.len() > reading.len() && primary != reading)
            .then(|| (ch, head.len(), format!("{head}{primary}{tail}")))
    })
}

impl Text {
    pub(super) fn new(title: &str, series: &str, external: &str, other: &str) -> Self {
        let title = title.to_lowercase();
        let series = series.to_lowercase();
        let mut names = Vec::new();
        add_readings(&mut names, &title);
        if !series.is_empty() && series != title {
            add_readings(&mut names, &series);
            names.push(series);
        }
        names.retain(|name| !name.is_empty() && name != &title);
        names.sort_unstable();
        names.dedup();
        let mut other = other.to_lowercase();
        let folded = fold(&other);
        if folded != other {
            other.push('\n');
            other.push_str(&folded);
        }
        Self {
            title,
            external: external.to_lowercase(),
            names,
            other,
        }
    }

    pub(super) fn spellings(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.title.as_str())
            .chain(self.names.iter().map(String::as_str))
            // A single insertion or deletion can change the length by one.
            .filter(|s| {
                (2..=MAX_TYPO_LENGTH + 1).contains(&s.chars().take(MAX_TYPO_LENGTH + 2).count())
            })
    }

    pub(super) fn tokens(&self) -> BTreeSet<String> {
        let mut terms = grams(&self.other);
        for name in self.names.iter().chain([&self.title, &self.external]) {
            terms.extend(grams(name));
        }
        terms
    }

    // A series or initials match alone does not establish that the user
    // entered the beginning of this particular title's pinyin.
    pub(super) fn pinyin_prefix(&self, query: &str) -> bool {
        self.matches_prefix(query, None)
    }

    pub(super) fn matches_prefix(&self, query: &str, alternate: Option<(char, usize)>) -> bool {
        let mut remaining = query;
        let mut verified = alternate.is_none();
        for ch in self.title.chars() {
            if let Some(pinyin) = ch.to_pinyin() {
                let syllable = pinyin.plain();
                if alternate == Some((ch, query.len() - remaining.len())) {
                    verified = true;
                }
                if syllable.starts_with(remaining) {
                    return verified;
                }
                let Some(rest) = remaining.strip_prefix(syllable) else {
                    return false;
                };
                remaining = rest;
            } else if ch.is_alphanumeric() {
                return false;
            }
        }
        false
    }

    pub(super) fn rank(&self, q: &str) -> Option<Rank> {
        if self.title == q || self.external == q {
            Some(Rank::Exact)
        } else if self.names.iter().any(|s| s == q) {
            Some(Rank::Equivalent)
        } else if self.title.starts_with(q) {
            Some(Rank::TitlePrefix)
        } else if self.names.iter().any(|s| s.starts_with(q)) {
            Some(Rank::NamePrefix)
        } else if self.title.contains(q) {
            Some(Rank::TitleFragment)
        } else if self.names.iter().any(|s| s.contains(q)) {
            Some(Rank::NameFragment)
        } else if self.other.contains(q) || self.external.contains(q) {
            Some(Rank::Metadata)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_approximate_matching_to_names() {
        for q in [
            "ab cd",
            "wtdh",
            "星空",
            "tt12345",
            "show.mkv",
            "x/y/z",
            &"a".repeat(33),
        ] {
            assert!(!allows_typo(q), "{q}");
        }
        for q in ["planet", "星际旅行", "サクラ", "blue planet"] {
            assert!(allows_typo(q), "{q}");
        }
        let text = Text::new("星际旅行", "Star Trek", "abcdef", "planet");
        let names: Vec<_> = text.spellings().collect();
        assert!(names.contains(&"star trek") && names.contains(&"星际旅行"));
        assert!(!names.contains(&"abcdef") && !names.contains(&"planet"));
    }

    #[test]
    fn preserves_latin_text_and_indexes_kana_readings() {
        let title = Text::new("TV カード", "さくら", "", "聲優");
        for q in ["tv カード", "tv かーど", "kaado", "sakura", "声优"] {
            assert!(title.rank(q).is_some(), "{q}");
            assert!(title.tokens().is_superset(&grams(q)));
        }
        assert_eq!(fold("abc-123 サクラ"), "abc-123 さくら");
        assert_eq!(fold("傳說"), "传说");
        assert_eq!(title.rank("kado"), None);
    }

    #[test]
    fn chinese_titles_and_initials_outrank_mentions() {
        let title = Text::new("我推的孩子", "Oshi no Ko", "TT123", "花泽香菜");
        for q in [
            "孩子",
            "wtdhz",
            "wotui",
            "wotuidehaizi",
            "oshi",
            "tt123",
            "香菜",
        ] {
            assert!(title.rank(q).is_some(), "{q}");
            assert!(title.tokens().is_superset(&grams(q)));
        }
        assert_eq!(title.rank("我推的孩子"), Some(Rank::Exact));
        assert!(title.rank("孩子") < title.rank("香菜"));
        assert_eq!(title.rank("推子"), None);
    }
}
