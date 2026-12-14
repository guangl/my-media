use super::text::{Rank, Text};
use pinyin::ToPinyin;
use std::collections::BTreeSet;

pub(super) struct Candidate {
    pub rank: Rank,
    pub id: String,
    title: Option<String>,
    suffix: bool,
}

impl Candidate {
    pub fn new(rank: Rank, id: String, text: Text, query: &str) -> Self {
        let eligible = match rank {
            Rank::TitlePrefix | Rank::TitleFragment => {
                query.chars().count() == 2 && query.chars().all(|ch| ch.to_pinyin().is_some())
            }
            Rank::NamePrefix => {
                query.len() >= 3
                    && query.bytes().all(|b| b.is_ascii_lowercase())
                    && text.pinyin_prefix(query)
            }
            _ => false,
        };
        Self {
            rank,
            id,
            suffix: eligible && rank == Rank::TitleFragment && text.title.ends_with(query),
            title: eligible.then_some(text.title),
        }
    }

    pub fn approximate(id: String) -> Self {
        Self {
            rank: Rank::Approximate,
            id,
            suffix: false,
            title: None,
        }
    }
}

// A matching companion title is evidence for the base work. Do not infer a
// relationship from an arbitrary shared prefix or demote standalone titles.
fn base_title(title: &str) -> Option<&str> {
    const SUFFIXES: &[&str] = &[
        "幕后花絮",
        "幕后",
        "花絮",
        "特辑",
        "特典",
        "预告片",
        "预告",
        "特别篇",
        "外传",
        "前传",
        "续篇",
        "续集",
        "导演剪辑版",
        "加长版",
        "修复版",
        "重制版",
    ];
    if let Some((base, subtitle)) = title.split_once('之')
        && base.chars().count() >= 3
        && subtitle.chars().count() >= 2
    {
        return Some(base);
    }
    let stem = SUFFIXES
        .iter()
        .find_map(|suffix| title.strip_suffix(suffix))?;
    let stem = stem.trim_end_matches([' ', '-', '：', ':', '·', '_']);
    (stem.chars().count() >= 2).then_some(stem)
}

pub(super) fn order(hits: Vec<Candidate>) -> Vec<String> {
    let titles: BTreeSet<_> = hits.iter().filter_map(|hit| hit.title.as_deref()).collect();
    let bases: BTreeSet<_> = titles.iter().filter_map(|s| base_title(s)).collect();
    // Keep exact matches ahead of every inferred relationship. For Latin
    // input, a literal title prefix also stays ahead of a generated reading.
    let mut ranked: Vec<_> = hits
        .iter()
        .map(|hit| {
            let title = hit.title.as_deref();
            let main = title.is_some_and(|s| bases.contains(s));
            let companion = title
                .and_then(base_title)
                .is_some_and(|base| titles.contains(base));
            let rank = match hit.rank {
                Rank::TitleFragment if main => Rank::TitlePrefix,
                rank => rank,
            };
            let full_pinyin = rank == Rank::NamePrefix && title.is_some();
            // Prefer a complete title ending to a match buried mid-title.
            // Prefix matches and literal titles retain their own tiers.
            (
                rank,
                !main,
                hit.rank,
                companion,
                !full_pinyin,
                !hit.suffix,
                &hit.id,
            )
        })
        .collect();
    ranked.sort_unstable();
    ranked.into_iter().map(|(.., id)| id.clone()).collect()
}
