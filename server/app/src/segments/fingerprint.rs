use crate::metrics;
use std::{collections::HashSet, ops::Range, process::Stdio};
use tokio::process::Command;

const FPS: usize = 4;
const RATE: usize = 8192;
const FRAME: usize = RATE / FPS;

// A short Haar wavelet packet splits mono PCM into 16 bands. Compare each
// band's energy with the frame average to tolerate changes in overall gain.
fn signature(frame: &[u8]) -> u64 {
    let mut energy = [0f64; 16];
    for samples in frame.as_chunks::<32>().0 {
        let mut x = [0f64; 16];
        for (v, pair) in x.iter_mut().zip(samples.as_chunks::<2>().0) {
            *v = i16::from_le_bytes([pair[0], pair[1]]) as f64;
        }
        for step in [1, 2, 4, 8] {
            for block in x.chunks_exact_mut(2 * step) {
                for i in 0..step {
                    let (a, b) = (block[i], block[i + step]);
                    block[i] = a + b;
                    block[i + step] = a - b;
                }
            }
        }
        for (e, v) in energy.iter_mut().zip(x) {
            *e += v * v;
        }
    }
    let average = energy.iter().sum::<f64>() / 16.;
    if average < (FRAME * 32 * 32) as f64 {
        return 0;
    }
    let mut hash = 0;
    for (i, e) in energy.iter().enumerate() {
        if *e > average * 0.4 {
            hash |= 1 << i;
        }
    }
    hash
}

pub(crate) async fn extract(path: &str, start: f64, length: f64, visual: bool) -> Option<Vec<u64>> {
    let _guard = metrics::background_child(true).await;
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-threads",
        "1",
        "-filter_threads",
        "1",
        "-ss",
        &start.to_string(),
        "-i",
        path,
        "-t",
        &length.to_string(),
    ]);
    if visual {
        cmd.args([
            "-map",
            "0:V:0",
            "-vf",
            "fps=4,scale=9:8:flags=area,format=gray",
            "-f",
            "rawvideo",
        ]);
    } else {
        cmd.args([
            "-map",
            "0:a:0",
            "-ac",
            "1",
            "-ar",
            &RATE.to_string(),
            "-f",
            "s16le",
        ]);
    }
    let output = cmd
        .arg("pipe:1")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }
    tokio::task::spawn_blocking(move || {
        if visual {
            return output
                .stdout
                .as_chunks::<72>()
                .0
                .iter()
                .map(gradient)
                .collect();
        }
        output
            .stdout
            .as_chunks::<{ FRAME * 2 }>()
            .0
            .iter()
            .map(|frame| signature(frame))
            .collect()
    })
    .await
    .ok()
}

// Horizontal difference hash. Ignore weak gradients to avoid matching
// compression noise in fades, blank frames and letterboxing.
fn gradient(frame: &[u8; 72]) -> u64 {
    let mut bits = 0u64;
    for row in frame.as_chunks::<9>().0 {
        for pair in row.windows(2) {
            bits = (bits << 1) | u64::from(pair[0].saturating_sub(pair[1]) > 6);
        }
    }
    if bits.count_ones() < 8 { 0 } else { bits }
}

// Walk diagonals so a repeated theme can begin at a different time in each
// episode. Reject silence, stationary tones and whole-window duplicates.
pub(super) fn align(a: &[u64], b: &[u64], visual: bool) -> Option<(f64, f64, bool)> {
    let tolerance = if visual { 5 } else { 1 };
    let mut best = 0..0;
    for shift in -(b.len() as isize)..a.len() as isize {
        let offset = shift.max(0) as usize;
        let peer = (-shift).max(0) as usize;
        let mut first = offset;
        let mut misses = 0;
        let mut distinct = HashSet::new();
        for (index, (&x, &y)) in a[offset..].iter().zip(&b[peer..]).enumerate() {
            let i = offset + index;
            if x == 0 || y == 0 || (x ^ y).count_ones() > tolerance {
                misses += 1;
                if misses >= 2 {
                    first = i + 1;
                    distinct.clear();
                }
                continue;
            }
            misses = 0;
            distinct.insert(x);
            let length = i + 1 - first;
            if length >= 12 * FPS && length > best.len() && distinct.len() >= 8 {
                best = first..i + 1;
            }
        }
    }
    let interrupted = best.is_empty() && !visual;
    if interrupted {
        best = interrupted_audio(a, b);
    }
    if best.is_empty() || best.len() >= a.len().min(b.len()) * 95 / 100 {
        return None;
    }
    Some((
        best.start as f64 / FPS as f64,
        best.end as f64 / FPS as f64,
        interrupted,
    ))
}

// An overlay can interrupt a theme. Only propose a manual candidate when
// two varied, exact audio runs agree on one offset. The intervening audio
// still needs evidence of the same theme, and never counts toward 12 seconds.
fn interrupted_audio(a: &[u64], b: &[u64]) -> Range<usize> {
    const ANCHOR: usize = 5 * FPS;
    let mut best = 0..0;
    let mut evidence = 0;
    for shift in -(b.len() as isize)..a.len() as isize {
        let offset = shift.max(0) as usize;
        let x = &a[offset..];
        let y = &b[(-shift).max(0) as usize..];
        let length = x.len().min(y.len());
        if length < 12 * FPS {
            continue;
        }
        let mut previous = 0..0;
        let mut i = 0;
        while i < length {
            if x[i] == 0 || x[i] != y[i] {
                i += 1;
                continue;
            }
            let start = i;
            while i < length && x[i] != 0 && x[i] == y[i] {
                i += 1;
            }
            if i - start < ANCHOR || x[start..i].iter().collect::<HashSet<_>>().len() < 8 {
                continue;
            }
            let matched = previous.len() + i - start;
            let gap = previous.end..start;
            if !previous.is_empty()
                && matched >= 12 * FPS
                && matched > evidence
                && gap.len() <= 10 * FPS
                && gap.len() * 3 <= matched * 2
                && related_audio(&x[gap.clone()], &y[gap])
            {
                best = offset + previous.start..offset + i;
                evidence = matched;
            }
            previous = start..i;
        }
    }
    best
}

fn related_audio(x: &[u64], y: &[u64]) -> bool {
    let mut misses = 0;
    let mut matching = 0;
    for (&a, &b) in x.iter().zip(y) {
        if a == 0 || b == 0 {
            return false;
        }
        if (a ^ b).count_ones() <= 1 {
            misses = 0;
            matching += 1;
        } else {
            misses += 1;
            if misses > FPS {
                return false;
            }
        }
    }
    matching * 2 >= x.len()
}
