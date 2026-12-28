//! Check cue bounds and compare activity against independent audio windows.
use super::Cue;

pub mod japanese;
pub mod speech;
#[cfg(test)]
mod tests;

const STEP_MS: i64 = 100;
const MAX_LAG: i64 = 10_000 / STEP_MS;
const LAGS: usize = (2 * MAX_LAG + 1) as usize;

/// Apply the same 250 ms end tolerance as SRT publication, before paying for translation.
pub fn within(cues: &[Cue], duration: f64, offset: i64) -> bool {
    let Some(limit) = ((duration * 1000.).round() as i64).checked_add(250) else {
        return false;
    };
    let mut last = 0;
    duration.is_finite()
        && duration > 0.
        && !cues.is_empty()
        && cues.iter().all(|cue| {
            let valid = cue.start >= last
                && cue.end > cue.start
                && cue.start.checked_add(offset).is_some_and(|t| t >= 0)
                && cue.end.checked_add(offset).is_some_and(|t| t <= limit);
            last = cue.start;
            valid
        })
}

/// Log energy prefix sums allow a candidate to score each distinct dialogue
/// interval in constant time, without retaining the sound or rescanning PCM.
pub struct Sample {
    start: i64,
    sums: Vec<f64>,
}

impl Sample {
    /// Silence does not warrant an additional speech recognizer pass.
    pub fn audible(&self) -> bool {
        self.sums.last().is_some_and(|sum| *sum > 0.)
    }

    /// Decode signed little-endian 8 kHz mono PCM in complete 100 ms frames.
    pub fn pcm(start_seconds: u32, bytes: &[u8]) -> Self {
        let frames = bytes.as_chunks::<1600>().0;
        let mut sums = Vec::with_capacity(frames.len() + 1);
        let mut total = 0.;
        sums.push(total);
        for frame in frames {
            let power = frame
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| f64::from(i16::from_le_bytes(*pair)).powi(2))
                .sum::<f64>()
                / 800.;
            // Ignore fluctuations near digital silence (about -60 dBFS).
            total += (power / 1024.).max(1.).ln();
            sums.push(total);
        }
        Self {
            start: i64::from(start_seconds) * 1000 / STEP_MS,
            sums,
        }
    }

    pub(super) fn estimate(&self, cues: &[Cue], margin: i64) -> Option<i64> {
        let scores = self.activity(cues, margin)?;
        let (index, &best) = scores
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))?;
        let lag = index as i64 - MAX_LAG;
        // Require a distinct peak (~3 dB above unrelated lags) including
        // when the best estimate is zero. Never reward a tiny shift over zero.
        let runner = scores
            .iter()
            .enumerate()
            .filter(|(i, _)| i.abs_diff(index) > 3 || (lag != 0 && *i as i64 == MAX_LAG))
            .map(|(_, &score)| score)
            .fold(f64::NEG_INFINITY, f64::max);
        (best - runner > 0.7).then_some(lag * STEP_MS)
    }

    fn activity(&self, cues: &[Cue], margin: i64) -> Option<[f64; LAGS]> {
        let len = self.sums.len() as i64 - 1;
        if len < 30 || len <= 2 * margin {
            return None;
        }
        let mut spans: Vec<(i64, i64)> = Vec::new();
        for cue in cues {
            let start = cue.start / STEP_MS - self.start;
            let end = cue.end / STEP_MS - self.start;
            if start < margin || end > len - margin || end <= start {
                continue;
            }
            if let Some((_, prev)) = spans.last_mut()
                && start <= *prev
            {
                *prev = (*prev).max(end);
            } else {
                spans.push((start, end));
            }
        }
        let active = spans.iter().map(|(a, b)| b - a).sum::<i64>();
        if spans.len() < 3 || active < 12 || active * 10 >= (len - 2 * margin) * 9 {
            return None;
        }
        let at = |index: i64| self.sums[index.clamp(0, len) as usize];
        let score = |lag| {
            spans
                .iter()
                .map(|&(start, end)| at(end + lag) - at(start + lag))
                .sum::<f64>()
                / active as f64
        };
        Some(std::array::from_fn(|i| score(i as i64 - MAX_LAG)))
    }
}

/// Alternative evidence only for a known edition with no requested shift.
/// All three independent regions must peak at exactly zero, with meaningful
/// contrast over the lag distribution. Never use this to estimate an offset.
pub fn confirms_zero(samples: &[Sample], cues: &[Cue]) -> bool {
    samples.len() == 3
        && samples.iter().enumerate().all(|(i, sample)| {
            if samples[..i].iter().any(|prior| {
                prior.start + (prior.sums.len() - 1) as i64 > sample.start
                    || prior.sums == sample.sums
            }) {
                return false;
            }
            let Some(scores) = sample.activity(cues, MAX_LAG) else {
                return false;
            };
            let zero = scores[MAX_LAG as usize];
            let mean = scores.iter().sum::<f64>() / LAGS as f64;
            let variance = scores.iter().map(|s| (s - mean).powi(2)).sum::<f64>() / LAGS as f64;
            zero - mean >= (2. * variance.sqrt()).max(0.1)
                && scores
                    .iter()
                    .enumerate()
                    .all(|(idx, score)| idx == MAX_LAG as usize || *score < zero)
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alignment {
    /// At least two separated samples agree on a constant offset in milliseconds.
    Consistent(i64),
    Inconclusive,
    Conflict,
}

/// Compare chronological windows. Repeated or overlapping windows cannot
/// independently corroborate a correction.
pub fn compare(samples: &[Sample], cues: &[Cue]) -> Alignment {
    if samples
        .windows(2)
        .any(|pair| pair[0].start + (pair[0].sums.len() - 1) as i64 > pair[1].start)
    {
        return Alignment::Inconclusive;
    }
    // Exclude dialogue close to seek boundaries so all lags see the same audio.
    let mut offsets: Vec<_> = samples
        .iter()
        .filter_map(|s| s.estimate(cues, MAX_LAG))
        .collect();
    if offsets.len() < 2 {
        return Alignment::Inconclusive;
    }
    offsets.sort_unstable();
    // A cut or drift cannot safely be repaired by moving the whole track.
    if offsets[offsets.len() - 1] - offsets[0] > 500 {
        return Alignment::Conflict;
    }
    let n = offsets.len();
    Alignment::Consistent((offsets[(n - 1) / 2] + offsets[n / 2]) / 2)
}
