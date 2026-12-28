//! Validate original Chinese dialogue against a normalized Chinese subtitle.
//! Never infer a correction from a phrase embedded halfway through a cue.
use super::{Clip, SECONDS};
use crate::{
    Cue,
    timing::{Alignment, japanese},
};

pub const ATTEMPTS: usize = 6;

fn third(start: u32, duration: f64) -> usize {
    ((f64::from(start) + f64::from(SECONDS) / 2.) * 3. / duration) as usize
}

fn covers(starts: &[u32], duration: f64) -> bool {
    (0..3).all(|part| starts.iter().any(|&start| third(start, duration) == part))
}

/// Keep a pair of separated samples per third. A short extract with plenty
/// of lines at the beginning cannot spend the budget for a later candidate.
pub fn windows(cues: &[Cue], duration: f64) -> Vec<u32> {
    if cues.len() < 7 {
        return Vec::new();
    }
    let starts = japanese::windows(cues, duration);
    if !covers(&starts, duration) {
        return Vec::new();
    }
    let mut plan = Vec::with_capacity(ATTEMPTS);
    for part in 0..3 {
        let mut group = starts
            .iter()
            .copied()
            .filter(|&s| third(s, duration) == part);
        if let Some(first) = group.next() {
            plan.push(first);
        }
        if let Some(last) = group.next_back() {
            plan.push(last);
        }
    }
    plan
}

/// Only confirmed, non-overlapping regions may establish coverage. A late
/// sample with one recognizable line must not validate an earlier excerpt.
pub fn compare(cues: &[Cue], duration: f64, clips: &[Clip]) -> Alignment {
    if clips.len() > ATTEMPTS {
        return Alignment::Inconclusive;
    }
    japanese::compare_regions(cues, duration, clips, |starts| covers(starts, duration))
}
