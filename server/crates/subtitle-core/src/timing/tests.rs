use super::{
    Alignment, Sample, compare,
    speech::{Clip, Script, Word},
    within,
};
use crate::{Cue, align, parse, render, render_text};

fn cue(start: i64, end: i64) -> Cue {
    Cue {
        start,
        end,
        text: "Hello".into(),
    }
}

#[test]
fn range_and_publication_agree_before_and_after_correction() {
    let cues = [cue(100, 900), cue(800, 1250)];
    assert!(within(&cues, 1., 0));
    assert!(within(&cues, 1., -100));
    assert!(!within(&cues, 1., -101));
    assert!(!within(&cues, 1., 1));
    assert!(render(&cues, 1., 0).is_err());
    let output = render_text(&cues, 1., -100).unwrap();
    let shifted = parse(output.as_bytes()).unwrap();
    assert_eq!(shifted[0].start, 0);
    assert_eq!(shifted[1].end, 1150);
    assert_eq!(shifted[1].text, "Hello");
    for shift in [1, -101, i64::MAX, i64::MIN] {
        assert!(render_text(&cues, 1., shift).is_err());
    }
    for duration in [0., -1., f64::NAN, f64::INFINITY, f64::MAX] {
        assert!(!within(&cues, duration, 0));
    }
    assert!(!within(&[], 1., 0));
    assert!(!within(&[cue(-10, 20)], 1., 100));
    assert!(!within(&[cue(100, 100)], 1., 0));
    assert!(!within(&[cue(100, 200), cue(90, 110)], 1., 0));
}

#[test]
fn language_neutral_rendering_keeps_the_output_limit() {
    let cues: Vec<_> = (0..1100)
        .map(|i| Cue {
            start: i * 1000,
            end: i * 1000 + 500,
            text: "A".repeat(4000),
        })
        .collect();
    assert_eq!(render_text(&cues, 1100., 0), Err("字幕过大"));
}

const STARTS: [i64; 4] = [120, 220, 295, 383];
const WINDOWS: [u32; 3] = [30, 400, 780];

fn dialogue() -> Vec<Cue> {
    WINDOWS
        .into_iter()
        .flat_map(|seconds| {
            STARTS.map(|frame| {
                let start = i64::from(seconds) * 1000 + frame * 100;
                cue(start, start + 1000)
            })
        })
        .collect()
}

fn sound(delays: &[i64]) -> Vec<u8> {
    let mut bytes = vec![0; 500 * 1600];
    for delay in delays {
        for frame in STARTS {
            let start = (frame + delay) as usize * 1600;
            bytes[start..start + 10 * 1600].fill(30);
        }
    }
    bytes
}

fn compare_windows(delays: [&[i64]; 3]) -> Alignment {
    let samples: Vec<_> = WINDOWS
        .into_iter()
        .zip(delays)
        .map(|(start, offsets)| Sample::pcm(start, &sound(offsets)))
        .collect();
    compare(&samples, &dialogue())
}

#[test]
fn distinguishes_verified_zero_from_drift_and_ambiguous_peaks() {
    assert_eq!(compare_windows([&[0]; 3]), Alignment::Consistent(0));
    assert_eq!(
        compare_windows([&[10], &[11], &[12]]),
        Alignment::Consistent(1100)
    );
    assert_eq!(
        compare_windows([&[-20], &[], &[-20]]),
        Alignment::Consistent(-2000)
    );
    assert_eq!(compare_windows([&[0], &[], &[10]]), Alignment::Conflict);
    assert_eq!(compare_windows([&[1], &[3], &[7]]), Alignment::Conflict);
    assert_eq!(compare_windows([&[10], &[], &[]]), Alignment::Inconclusive);
    assert_eq!(compare_windows([&[]; 3]), Alignment::Inconclusive);
    assert_eq!(compare_windows([&[-10, 10]; 3]), Alignment::Inconclusive);
}

#[test]
fn single_clip_alignment_still_uses_the_opening_dialogue() {
    let cues = [2_000, 12_000, 19_500].map(|ms| cue(ms, ms + 1000));
    assert_eq!(align(&cues, &sound(&[-90])), 1000);
}

#[test]
fn repeated_or_continuous_activity_cannot_establish_alignment() {
    let duplicate = [(); 2].map(|_| Sample::pcm(WINDOWS[0], &sound(&[10])));
    assert_eq!(compare(&duplicate, &dialogue()), Alignment::Inconclusive);
    let samples = [
        Sample::pcm(0, &sound(&[10])),
        Sample::pcm(100, &sound(&[10])),
    ];
    for start in [12_000, 22_000, 29_500] {
        let repeated: Vec<_> = (0..5).map(|_| cue(start, start + 1000)).collect();
        assert_eq!(align(&repeated, &sound(&[10])), 0);
    }
    let crowded = [
        cue(10_000, 20_000),
        cue(20_100, 30_000),
        cue(30_100, 40_000),
    ];
    assert_eq!(compare(&samples, &crowded), Alignment::Inconclusive);
    assert_eq!(align(&crowded, &[]), 0);
    assert_eq!(align(&[cue(20_000, 1)], &sound(&[10])), 0);
}

fn phrases() -> Vec<Cue> {
    [10, 16, 22, 130, 136, 142]
        .into_iter()
        .zip([
            "Please bring the lantern.",
            "Everyone follows your footsteps.",
            "Where does the river start?",
            "Leave your keys outside.",
            "Tonight we cross over.",
            "Someone found our map!",
        ])
        .map(|(seconds, line)| Cue {
            start: seconds * 1000,
            end: seconds * 1000 + 2000,
            text: line.into(),
        })
        .collect()
}

fn recognized(shifts: [i64; 2]) -> [Clip; 2] {
    let cues = phrases();
    [0, 1].map(|i| {
        let start = [6, 126][i];
        let mut words = Vec::new();
        for cue in &cues[i * 3..i * 3 + 3] {
            for (j, word) in cue.text.split_whitespace().enumerate() {
                words.push(Word {
                    text: word.trim_end_matches(['.', '?', '!']).to_lowercase(),
                    onset: cue.start - i64::from(start) * 1000 + shifts[i] + j as i64 * 200,
                    confidence: 0.95,
                });
            }
        }
        Clip { start, words }
    })
}

#[test]
fn compares_separated_lines_before_applying_a_global_shift() {
    let cues = phrases();
    let script = Script::new(&cues);
    assert_eq!(script.windows(700.), Some([6, 126]));
    assert_eq!(
        script.compare(&recognized([280, 130])),
        Alignment::Consistent(0)
    );
    assert_eq!(
        script.compare(&recognized([-1800, -2000])),
        Alignment::Consistent(-1900)
    );
    assert_eq!(
        script.compare(&recognized([700, 980])),
        Alignment::Consistent(840)
    );
    assert_eq!(
        script.compare(&recognized([450, 650])),
        Alignment::Inconclusive
    );
    assert_eq!(script.compare(&recognized([0, 2000])), Alignment::Conflict);
    assert_eq!(
        script.compare(&recognized([0, 0])[..1]),
        Alignment::Inconclusive
    );
    assert_eq!(Script::new(&cues[..3]).windows(700.), None);
}

#[test]
fn ignores_ambiguous_low_confidence_or_inconsistent_phrases() {
    let mut cues = phrases();
    let script = Script::new(&cues);
    let mut clips = recognized([0, 0]);
    clips[1].start = clips[0].start;
    assert_eq!(script.compare(&clips), Alignment::Inconclusive);
    let mut clips = recognized([0, 0]);
    for word in &mut clips[0].words[..4] {
        word.confidence = 0.6;
    }
    assert_eq!(script.compare(&clips), Alignment::Inconclusive);
    let mut clips = recognized([0, 0]);
    clips[0].words[3].onset += 1500;
    assert_eq!(script.compare(&clips), Alignment::Inconclusive);
    let mut clips = recognized([0, 0]);
    for word in &mut clips[0].words[4..8] {
        word.onset += 900;
    }
    assert_eq!(script.compare(&clips), Alignment::Inconclusive);
    cues[4].text = cues[1].text.clone();
    assert_eq!(
        Script::new(&cues).compare(&recognized([0, 0])),
        Alignment::Inconclusive
    );
}
