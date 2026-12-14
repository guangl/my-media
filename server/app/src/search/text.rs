use pinyin::ToPinyin;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Serialize, Deserialize)]
pub(super) struct Text {
    title: String,
    external: String,
    names: Vec<String>,
    other: String,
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
        let title = title.to_lowercase();
        let series = series.to_lowercase();
        let mut names = Vec::from(readings(&title));
        if series != title {
            names.extend(readings(&series));
            names.push(series);
        }
        Self {
            title,
            external: external.to_lowercase(),
            names,
            other: other.to_lowercase(),
        }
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
}
