//! Locate independent windows by content. The sign index only proposes
//! candidates. Normalized correlation across the full window decides.
use super::UNMAPPED;
use crate::{Result, playback::run};
use std::{path::Path, process::Command};

const RATE: usize = 400;
const WINDOW: usize = RATE * 3;
const STEP: usize = 17;

pub(super) fn decode(path: &Path) -> Result<Vec<i16>> {
    let pcm = run(
        Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-xerror",
                "-protocol_whitelist",
                "file",
                "-i",
            ])
            .arg(path)
            .args([
                "-map", "0:a:0", "-ac", "1", "-ar", "400", "-f", "s16le", "pipe:1",
            ]),
        600,
    )?;
    Ok(pcm
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| i16::from_le_bytes(*p))
        .collect())
}

fn signature(data: &[i16]) -> usize {
    (0..16).fold(0, |v, i| (v << 1) | usize::from(data[i * STEP] > 0))
}

pub(super) struct Audio<'a> {
    before: &'a [i16],
    after: &'a [i16],
    index: Vec<Vec<u32>>,
}

impl<'a> Audio<'a> {
    pub(super) fn new(before: &'a [i16], after: &'a [i16]) -> Result<Self> {
        if before.len().min(after.len()) < WINDOW {
            return Err(UNMAPPED);
        }
        let mut index = vec![vec![]; 65536];
        for (i, w) in after.windows(16 * STEP).enumerate() {
            index[signature(w)].push(i as u32);
        }
        Ok(Self {
            before,
            after,
            index,
        })
    }

    pub(super) fn locate(&self, ms: i64) -> Result<i64> {
        let center = usize::try_from(ms).map_err(|_| UNMAPPED)? * RATE / 1000;
        if center >= self.before.len() {
            return Err(UNMAPPED);
        }
        let start = center
            .saturating_sub(WINDOW / 2)
            .min(self.before.len() - WINDOW);
        let a = &self.before[start..start + WINDOW];
        let power = |v: &[i16]| v.iter().map(|&x| i64::from(x).pow(2)).sum::<i64>() as f64;
        let aa = power(a);
        if aa < WINDOW as f64 * 100. {
            return Err(UNMAPPED);
        }
        let mut best = None;
        let mut score = 0.;
        for offset in [0, 300, 600, 900] {
            let hits = &self.index[signature(&a[offset..])];
            if hits.len() > 2048 {
                continue;
            }
            for &hit in hits {
                let Some(pos) = (hit as usize).checked_sub(offset) else {
                    continue;
                };
                let Some(b) = self.after.get(pos..pos + WINDOW) else {
                    continue;
                };
                let ab = a
                    .iter()
                    .zip(b)
                    .map(|(&x, &y)| i64::from(x) * i64::from(y))
                    .sum::<i64>() as f64;
                if ab <= 0. {
                    continue;
                }
                let correlation = ab / (aa * power(b)).sqrt();
                if correlation < 0.88 {
                    continue;
                }
                let delta = pos as i64 - start as i64;
                if best.is_some_and(|prev: i64| prev.abs_diff(delta) > 32) {
                    return Err(UNMAPPED);
                }
                if correlation > score {
                    best = Some(delta);
                    score = correlation;
                }
            }
        }
        let delta = best.ok_or(UNMAPPED)?;
        // A matching background track must not hide a cut through the window.
        let pos = (start as i64 + delta) as usize;
        for (x, y) in a
            .as_chunks::<RATE>()
            .0
            .iter()
            .zip(self.after[pos..pos + WINDOW].as_chunks::<RATE>().0.iter())
        {
            let xy = x
                .iter()
                .zip(y)
                .map(|(&m, &n)| i64::from(m) * i64::from(n))
                .sum::<i64>() as f64;
            if xy <= 0.85 * (power(x) * power(y)).sqrt() {
                return Err(UNMAPPED);
            }
        }
        Ok(ms + delta * 1000 / RATE as i64)
    }
}
