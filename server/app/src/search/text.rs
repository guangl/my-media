use pinyin::ToPinyin;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use wana_kana::ConvertJapanese;

#[derive(Serialize, Deserialize)]
pub(super) struct Text {
    title: String,
    external: String,
    names: Vec<String>,
    other: String,
}

// Fold the parallel full-width kana ranges without interpreting Latin text
// (including paths and external IDs) as Japanese input.
pub(super) fn normalize(input: &str) -> String {
    let lower = input.to_lowercase();
    if lower.is_ascii() {
        return lower;
    }
    hanconv::t2s(lower)
        .chars()
        .map(|ch| match ch {
            'ァ'..='ヶ' => char::from_u32(ch as u32 - 0x60).unwrap(),
            _ => ch,
        })
        .collect()
}

pub(super) fn spelling(input: &str) -> bool {
    (5..=48).contains(&input.len()) && input.bytes().all(|b| b.is_ascii_alphabetic())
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

impl Text {
    pub(super) fn new(title: &str, series: &str, external: &str, other: &str) -> Self {
        let title = normalize(title);
        let series = normalize(series);
        let mut names = Vec::new();
        let mut add = |name: &str| {
            names.extend(readings(name));
            if name.chars().any(|ch| ('ぁ'..='ゖ').contains(&ch)) {
                names.push(name.to_romaji());
            }
        };
        add(&title);
        if series != title {
            add(&series);
            names.push(series);
        }
        names.sort_unstable();
        names.dedup();
        names.retain(|s| !s.is_empty() && *s != title);
        Self {
            title,
            external: normalize(external),
            names,
            other: normalize(other),
        }
    }

    pub(super) fn spellings(&self) -> impl Iterator<Item = &str> {
        self.names
            .iter()
            .chain([&self.title])
            .map(String::as_str)
            .filter(|s| spelling(s))
    }

    pub(super) fn tokens(&self) -> BTreeSet<String> {
        let mut terms = grams(&self.other);
        for name in self.names.iter().chain([&self.title, &self.external]) {
            terms.extend(grams(name));
        }
        terms
    }

    pub(super) fn rank(&self, q: &str) -> Option<u8> {
        if self.title == q || self.external == q {
            Some(0)
        } else if self.names.iter().any(|s| s == q) {
            Some(1)
        } else if self.title.starts_with(q) {
            Some(2)
        } else if self.names.iter().any(|s| s.starts_with(q)) {
            Some(3)
        } else if self.title.contains(q) {
            Some(4)
        } else if self.names.iter().any(|s| s.contains(q)) {
            Some(5)
        } else if self.other.contains(q) || self.external.contains(q) {
            Some(6)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(title.rank("我推的孩子"), Some(0));
        assert!(title.rank("孩子") < title.rank("香菜"));
        assert_eq!(title.rank("推子"), None);
    }

    #[test]
    fn folds_scripts_without_transliterating_latin_paths() {
        let text = Text::new("龍與星", "ツバメ", "ID-08", "Music/KANA/風聲");
        assert_eq!(text.rank("龙与星"), Some(0));
        assert_eq!(text.rank("つばめ"), Some(1));
        assert_eq!(text.rank("tsubame"), Some(1));
        assert_eq!(text.rank("music/kana/风声"), Some(6));
        assert_eq!(text.rank("id-08"), Some(0));
        assert!(text.tokens().is_superset(&grams("tsubame")));
    }

    #[test]
    fn limits_typo_matching_to_bounded_alphabetic_names() {
        let text = Text::new("Aurora", "Space 9", "uniqueid", "synopsis");
        assert_eq!(text.spellings().collect::<Vec<_>>(), ["aurora"]);
        assert!(spelling("abcde") && spelling(&"x".repeat(48)));
        for excluded in ["abcd", "abcde1", "ab-cde", "あいう", &"x".repeat(49)] {
            assert!(!spelling(excluded));
        }
    }
}
