//! Cross-check a Japanese transcript against short, separated audio samples.
//! A translated file can inherit this evidence only with identical cue times.
use super::{
    Alignment,
    speech::{Clip, SECONDS},
    within,
};
use crate::Cue;
use std::collections::{HashMap, HashSet};

pub const REGIONS: usize = 10;
const SEARCH_MS: i64 = 16_000;
const VETO_MS: i64 = 2 * SEARCH_MS;
const MAX_CUE_MS: i64 = 12_000;
const MAX_GAP_MS: i64 = 1_500;

pub fn letter(c: char) -> bool {
    matches!(c, 'ぁ'..='ん' | 'ァ'..='ヶ' | '一'..='龯')
}

/// Sample the densest dialogue in each region. Avoid repeated recognizer
/// work across candidates and windows that only cover a couple of signs.
pub fn windows(cues: &[Cue], duration: f64) -> Vec<u32> {
    if !within(cues, duration, 0) || duration > 21600. || duration < 3. * f64::from(SECONDS) {
        return Vec::new();
    }
    let mut score = vec![0; duration as usize / SECONDS as usize];
    let span = i64::from(SECONDS) * 1000;
    for c in cues {
        let i = (c.start / span) as usize;
        if c.start % span >= 1000
            && c.end <= (i as i64 + 1) * span - 1000
            && let Some(value) = score.get_mut(i)
        {
            *value += c.text.chars().filter(|c| letter(*c)).take(30).count();
        }
    }
    let mut best = [(0, 0); REGIONS];
    for (i, n) in score.into_iter().enumerate() {
        let start = i as u32 * SECONDS;
        let region = (f64::from(start) * REGIONS as f64 / duration) as usize;
        if n >= 50 && n > best[region].0 {
            best[region] = (n, start);
        }
    }
    best.iter()
        .filter_map(|&(n, start)| (n > 0).then_some(start))
        .collect()
}

// Each four-character phrase must be distinctive and occur just once on
// both sides. A long, frequently repeated expression still gets one vote.
type Phrases = HashMap<[char; 4], Option<i64>>;

fn phrases(text: &[(char, i64)], index: &mut Phrases) {
    for chunk in text.windows(4) {
        let key = [chunk[0].0, chunk[1].0, chunk[2].0, chunk[3].0];
        let mut sorted = key;
        sorted.sort_unstable();
        if sorted.windows(2).filter(|pair| pair[0] != pair[1]).count() < 2 {
            continue;
        }
        index
            .entry(key)
            .and_modify(|at| *at = None)
            .or_insert(Some(chunk[2].1));
    }
}

#[derive(Default)]
struct Evidence {
    hits: Vec<usize>,
    misses: usize,
    distant: Vec<(i64, usize)>,
}

impl Evidence {
    fn conflict(&mut self, aligned: &HashSet<usize>) -> bool {
        let needed = (self.hits.len() + 1).max(3);
        if self.misses >= needed {
            return true;
        }
        // Outside the normal search, require a cluster of similar signed
        // offsets from distinct lines. These never count toward confirmation.
        if self.distant.len() < needed {
            return false;
        }
        // A phrase heard again in an adjacent clip is not an independent
        // sign of a different cut if it also aligned at its actual cue.
        self.distant.retain(|(_, i)| !aligned.contains(i));
        self.distant.sort_unstable();
        self.distant
            .windows(needed)
            .any(|group| group[needed - 1].0 - group[0].0 <= 1500)
    }
}

fn compare_clip(cues: &[Cue], clip: &Clip) -> Evidence {
    let start = i64::from(clip.start) * 1000;
    let end = start + i64::from(SECONDS) * 1000;
    let mut script = Phrases::new();
    // Keep the outer band separate so a distant repeat cannot suppress an
    // otherwise unique local phrase. The timeline has already been sorted.
    let mut outer = Phrases::new();
    let first = cues.partition_point(|cue| cue.start < start - VETO_MS - MAX_CUE_MS);
    for (i, cue) in cues.iter().enumerate().skip(first) {
        if cue.start > end + VETO_MS {
            break;
        }
        if cue.end < start - VETO_MS || cue.end - cue.start > MAX_CUE_MS {
            continue;
        }
        let line: Vec<_> = cue
            .text
            .chars()
            .filter(|c| letter(*c))
            .map(|c| (c, i as i64))
            .collect();
        if cue.end < start - SEARCH_MS || cue.start > end + SEARCH_MS {
            phrases(&line, &mut outer);
        } else {
            phrases(&line, &mut script);
        }
    }
    let mut audio = Phrases::new();
    let mut heard: Vec<(char, i64)> = Vec::new();
    for word in &clip.words {
        // A missing word, uncertain token or pause must not create a new
        // phrase by joining unrelated sounds on either side.
        let usable = (0.20..=1.0).contains(&word.confidence)
            && (0..=end - start).contains(&word.onset)
            && word.text.chars().any(letter);
        if !usable
            || heard
                .last()
                .is_some_and(|&(_, last)| !(0..=MAX_GAP_MS).contains(&(start + word.onset - last)))
        {
            phrases(&heard, &mut audio);
            heard.clear();
        }
        if usable {
            heard.extend(
                word.text
                    .chars()
                    .filter(|c| letter(*c))
                    .map(|c| (c, start + word.onset)),
            );
        }
    }
    phrases(&heard, &mut audio);
    let mut times: HashMap<usize, Vec<i64>> = HashMap::new();
    let mut distant: HashMap<usize, Vec<i64>> = HashMap::new();
    for (key, pos) in audio {
        let Some(at) = pos else { continue };
        let local = script.get(&key);
        let far = outer.get(&key);
        let Some(&Some(i)) = local.or(far) else {
            continue;
        };
        let cue = &cues[i as usize];
        if (cue.start - SEARCH_MS..=cue.end + SEARCH_MS).contains(&at) {
            times.entry(i as usize).or_default().push(at);
        } else if (local.is_none() || far.is_none()) && (at - cue.start).abs() <= VETO_MS {
            distant.entry(i as usize).or_default().push(at - cue.start);
        }
    }
    let mut evidence = Evidence::default();
    for (index, mut offsets) in distant {
        if !times.contains_key(&index) {
            offsets.sort_unstable();
            evidence.distant.push((offsets[offsets.len() / 2], index));
        }
    }
    for (index, mut points) in times {
        let cue = &cues[index];
        points.sort_unstable();
        let at = points[points.len() / 2];
        if (cue.start - 750..=cue.end + 750).contains(&at) {
            evidence.hits.push(index);
        } else if !(cue.start - 1500..=cue.end + 1500).contains(&at) {
            evidence.misses += 1;
        }
    }
    evidence
}

/// Only confirm the original timing. A cut-dependent delay cannot be
/// corrected by a global shift, so it requires another release.
pub fn compare(cues: &[Cue], duration: f64, clips: &[Clip]) -> Alignment {
    compare_regions(cues, duration, clips, |_| true)
}

// Chinese also uses distinctive four-character phrases. A release found by
// title needs corroboration throughout the film, including the final third.
pub(super) fn compare_regions(
    cues: &[Cue],
    duration: f64,
    clips: &[Clip],
    coverage: impl FnOnce(&[u32]) -> bool,
) -> Alignment {
    if !within(cues, duration, 0)
        || clips.len() > REGIONS
        || clips
            .windows(2)
            .any(|p| p[0].start.saturating_add(SECONDS) > p[1].start)
        || clips
            .iter()
            .any(|c| f64::from(c.start) + f64::from(SECONDS) > duration)
    {
        return Alignment::Inconclusive;
    }
    let samples: Vec<_> = clips.iter().map(|clip| compare_clip(cues, clip)).collect();
    let aligned: HashSet<_> = samples
        .iter()
        .flat_map(|s| s.hits.iter().copied())
        .collect();
    let mut starts = Vec::new();
    let mut confirmed = HashSet::new();
    for (clip, mut evidence) in clips.iter().zip(samples) {
        if evidence.conflict(&aligned) {
            return Alignment::Conflict;
        }
        // A line straddling two clips is still only one piece of evidence.
        // A weak clip must neither claim it nor extend the confirmed span.
        evidence.hits.retain(|i| !confirmed.contains(i));
        if evidence.hits.len() >= 2 && evidence.hits.len() > evidence.misses {
            starts.push(clip.start);
            confirmed.extend(evidence.hits);
        }
    }
    if starts.len() >= 3
        && confirmed.len() >= 7
        && f64::from(starts[starts.len() - 1] - starts[0]) >= duration / 3.
        && coverage(&starts)
    {
        Alignment::Consistent(0)
    } else {
        Alignment::Inconclusive
    }
}
