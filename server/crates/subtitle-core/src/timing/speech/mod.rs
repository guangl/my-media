//! Confirm a timeline using precise, independently recognized word onsets.
//! A subtitle often remains visible after someone stops speaking. Its end time
//! and the recognizer's coarse segment boundaries are both poor anchors.
use super::{Alignment, within};
use crate::Cue;
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

pub mod chinese;

pub const SECONDS: u32 = 29;
const TOLERANCE: i64 = 500;

pub struct Word {
    pub text: String,
    pub onset: i64,
    pub confidence: f64,
}

pub struct Clip {
    pub start: u32,
    pub words: Vec<Word>,
}

impl Clip {
    fn valid(&self) -> bool {
        self.words.len() <= 512
            && self.words.iter().all(|word| {
                (0..=i64::from(SECONDS) * 1000).contains(&word.onset)
                    && (0. ..=1.).contains(&word.confidence)
            })
    }
}

pub struct Script<'a> {
    cues: &'a [Cue],
    lines: Vec<Vec<String>>,
}

impl<'a> Script<'a> {
    pub fn new(cues: &'a [Cue]) -> Self {
        // Only prefixes are matched. Bound allocation even for styled lyrics.
        let lines = cues
            .iter()
            .map(|cue| {
                cue.text
                    .split(|c: char| !c.is_alphabetic())
                    .filter(|s| !s.is_empty())
                    .take(16)
                    .map(str::to_lowercase)
                    .collect()
            })
            .collect();
        Self { cues, lines }
    }

    /// Choose distinct dialogue-rich regions with four seconds of padding.
    /// Each cue participates in at most 22 scores, even on very dense tracks.
    pub fn windows(&self, duration: f64) -> Option<[u32; 2]> {
        if self.cues.len() < 6 || !within(self.cues, duration, 0) {
            return None;
        }
        let latest = (duration as u32).checked_sub(SECONDS)?;
        let span = self.cues.last()?.end - self.cues.first()?.start;
        let separation = (span / 4000).max(60) as u32;
        let mut ranked = Vec::new();
        let mut previous = None;
        for cue in self.cues {
            let start = (cue.start / 1000 - 4).max(0) as u32;
            let start = start.min(latest);
            if previous == Some(start) {
                continue;
            }
            previous = Some(start);
            let from = i64::from(start + 4) * 1000;
            let until = i64::from(start + SECONDS - 4) * 1000;
            let mut phrases = 0;
            let mut vocabulary = HashSet::new();
            let first = self.cues.partition_point(|cue| cue.start < from);
            for i in first..self.cues.len() {
                if self.cues[i].start > until {
                    break;
                }
                let words = &self.lines[i];
                if self.cues[i].end <= until && words.len() >= 2 {
                    phrases += usize::from(words.len() >= 4);
                    vocabulary.extend(words.iter().filter(|w| w.chars().count() > 1));
                }
            }
            if phrases >= 3 {
                let score: usize = vocabulary.iter().map(|w| w.chars().take(6).count()).sum();
                ranked.push((Reverse(score), start));
            }
        }
        ranked.sort_unstable();
        let (_, first) = *ranked.first()?;
        let (_, second) = ranked
            .into_iter()
            .find(|(_, t)| t.abs_diff(first) >= separation)?;
        Some([first.min(second), first.max(second)])
    }

    fn delay(&self, clip: &Clip) -> Option<i64> {
        let start = i64::from(clip.start) * 1000;
        let end = start + i64::from(SECONDS) * 1000;
        let mut votes = Vec::new();
        let mut previous = None;
        for (cue, line) in self.cues.iter().zip(&self.lines) {
            if cue.start < start || cue.end > end || line.len() < 4 {
                continue;
            }
            let Some((onset, length)) = phrase(line, cue.end - cue.start, &clip.words) else {
                continue;
            };
            // An identical prompt on another cue could identify a different scene.
            if self
                .lines
                .iter()
                .filter(|s| s.starts_with(&line[..length]))
                .take(2)
                .count()
                != 1
            {
                continue;
            }
            if previous.is_some_and(|last| onset <= last) {
                return None;
            }
            previous = Some(onset);
            votes.push((onset, start + onset - cue.start));
        }
        if votes.len() < 3 || votes.last()?.0 - votes.first()?.0 < 4000 {
            return None;
        }
        votes.sort_unstable_by_key(|v| v.1);
        let n = votes.len();
        let required = (2 * n).div_ceil(3).max(3);
        if !votes
            .windows(required)
            .any(|group| group[required - 1].1 - group[0].1 <= TOLERANCE)
        {
            return None;
        }
        Some((votes[(n - 1) / 2].1 + votes[n / 2].1) / 2)
    }

    // A different edit can put the entire dialogue outside both local windows.
    // Only use distant matches to reject a cut, never to shift or approve it.
    fn different_cut(&self, clips: [&Clip; 2]) -> bool {
        let mut unique = HashMap::new();
        for (index, line) in self.lines.iter().enumerate() {
            let [a, b, c, d, ..] = line.as_slice() else {
                continue;
            };
            unique
                .entry([a, b, c, d])
                .and_modify(|entry| *entry = None)
                .or_insert(Some(index));
        }
        let mut earliest = i64::MAX;
        let mut latest = i64::MIN;
        let mut total = 0;
        for clip in clips {
            let mut first = None;
            let mut last = 0;
            let mut end = 0;
            for (pos, words) in clip.words.windows(4).enumerate() {
                if pos < end {
                    continue;
                }
                let key = [
                    &words[0].text,
                    &words[1].text,
                    &words[2].text,
                    &words[3].text,
                ];
                let Some(&Some(i)) = unique.get(&key) else {
                    continue;
                };
                let cue = &self.cues[i];
                let Some((onset, n)) = phrase(&self.lines[i], cue.end - cue.start, &clip.words)
                else {
                    continue;
                };
                let offset = i64::from(clip.start) * 1000 + onset - cue.start;
                earliest = earliest.min(offset);
                latest = latest.max(offset);
                if offset.abs() <= 10_000 || latest - earliest > TOLERANCE {
                    return false;
                }
                first.get_or_insert(onset);
                last = onset;
                end = pos + n;
                total += 1;
            }
            // At least two independent lines in each region, five in total.
            if first.is_none_or(|onset| last - onset < 4000) {
                return false;
            }
        }
        total >= 5
    }

    pub fn compare(&self, clips: &[Clip]) -> Alignment {
        let [first, second] = clips else {
            return Alignment::Inconclusive;
        };
        if first.start.abs_diff(second.start) < 60 || !first.valid() || !second.valid() {
            return Alignment::Inconclusive;
        }
        let (Some(a), Some(b)) = (self.delay(first), self.delay(second)) else {
            if self.different_cut([first, second]) {
                return Alignment::Conflict;
            }
            return Alignment::Inconclusive;
        };
        if a.abs() > 10000 || b.abs() > 10000 || (a - b).abs() > TOLERANCE {
            return Alignment::Conflict;
        }
        // Avoid nudging a track for normal subtitle lead-in or punctuation.
        if a.abs().max(b.abs()) <= TOLERANCE {
            Alignment::Consistent(0)
        } else if a.abs().min(b.abs()) <= TOLERANCE {
            Alignment::Inconclusive
        } else {
            Alignment::Consistent((a + b) / 2)
        }
    }
}

fn phrase(line: &[String], duration: i64, spoken: &[Word]) -> Option<(i64, usize)> {
    let prefix = &line[..4];
    if prefix.iter().collect::<HashSet<_>>().len() < 3
        || prefix.iter().map(|w| w.chars().count()).sum::<usize>() < 10
    {
        return None;
    }
    let mut matches = spoken
        .windows(4)
        .enumerate()
        .filter(|(_, words)| words.iter().zip(prefix).all(|(w, s)| w.text == *s));
    let (index, _) = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let n = spoken[index..]
        .iter()
        .zip(line)
        .take(8)
        .take_while(|(w, s)| w.text == **s)
        .count();
    let words = &spoken[index..index + n];
    let onset = words[0].onset;
    let span = words[n - 1].onset - onset;
    if !(200..=duration + 250).contains(&span)
        || words
            .windows(2)
            .any(|v| !(0..=1000).contains(&(v[1].onset - v[0].onset)))
        || words.iter().map(|w| w.confidence).sum::<f64>() < 0.70 * n as f64
    {
        return None;
    }
    Some((onset, n))
}
