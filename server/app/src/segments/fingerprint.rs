use crate::metrics;
use std::{collections::HashSet, process::Stdio};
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
    let _guard = metrics::Counter::enter(&metrics::CHILDREN);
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
pub(super) fn align(a: &[u64], b: &[u64], visual: bool) -> Option<(f64, f64)> {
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
    if best.is_empty() || best.len() >= a.len().min(b.len()) * 95 / 100 {
        return None;
    }
    Some((best.start as f64 / FPS as f64, best.end as f64 / FPS as f64))
}
