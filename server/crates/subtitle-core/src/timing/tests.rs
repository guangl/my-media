use super::{
    Alignment, Sample, compare, confirms_zero, japanese,
    speech::{Clip, SECONDS, Script, Word, chinese},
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

const CHINESE_DURATION: f64 = 232.;

fn chinese_dialogue() -> (Vec<Cue>, Vec<Clip>) {
    let sentences = [
        "明天上午准备去公园旁边散步",
        "今天的天气确实比昨天好多了",
        "沿着桥下的小路一直走到河边",
        "听说那里的桃花已经全部开了",
        "如果有时间可以到我家来坐坐",
        "刚才我在学校的图书馆里看书",
        "有许多关于动物世界的短篇故事",
        "水果已经洗好放在厨房的桌子上",
        "上个星期我们参观了城市博物馆",
        "工作人员仔细介绍了各个展厅",
        "孩子们喜欢蓝色的小汽车模型",
        "下一站计划去动物园看大熊猫",
        "今天下午有可能还会下一场雨",
        "出门的时候记得带一把长雨伞",
        "晚饭以后我打算到附近超市买菜",
        "准备早餐需要的东西都写在纸上了",
    ];
    let mut cues = Vec::new();
    let mut clips = Vec::new();
    for (region, start) in [0, 58, 116, 203].into_iter().enumerate() {
        let mut words = Vec::new();
        for (i, point) in [5000, 11000, 17000, 23000].into_iter().enumerate() {
            let text = sentences[region * 4 + i];
            let onset = i64::from(start) * 1000 + point;
            cues.push(Cue {
                start: onset,
                end: onset + 2400,
                text: text.into(),
            });
            for (j, ch) in text.chars().enumerate() {
                words.push(Word {
                    text: ch.to_string(),
                    onset: point + j as i64 * 140,
                    confidence: 0.91,
                });
            }
        }
        clips.push(Clip { start, words });
    }
    (cues, clips)
}

#[test]
fn chinese_dialogue_needs_confirmed_lines_in_each_third_not_only_an_early_excerpt() {
    let (cues, mut clips) = chinese_dialogue();
    let duration = CHINESE_DURATION;
    assert_eq!(chinese::windows(&cues, duration), [0, 58, 116, 203]);
    assert_eq!(
        chinese::compare(&cues, duration, &clips),
        Alignment::Consistent(0)
    );
    assert!(chinese::windows(&cues[..12], duration).is_empty());
    assert_eq!(
        chinese::compare(&cues, duration, &clips[..3]),
        Alignment::Inconclusive
    );
    let last = &mut clips[3];
    for word in &mut last.words {
        if word.onset >= 11000 {
            word.confidence = 0.05;
        }
    }
    assert_eq!(
        chinese::compare(&cues, duration, &clips),
        Alignment::Inconclusive
    );
}

#[test]
fn chinese_alignment_rejects_early_and_late_offsets_instead_of_shifting_the_track() {
    for shift in [-4400, 4400] {
        let (cues, mut clips) = chinese_dialogue();
        for word in &mut clips[3].words {
            word.onset += shift;
        }
        assert_eq!(
            chinese::compare(&cues, CHINESE_DURATION, &clips),
            Alignment::Conflict
        );
        for clip in &mut clips[..3] {
            for word in &mut clip.words {
                word.onset += shift;
            }
        }
        assert_eq!(
            chinese::compare(&cues, CHINESE_DURATION, &clips),
            Alignment::Conflict
        );
    }
}

#[test]
fn chinese_plans_include_both_ends_of_long_films_with_a_fixed_budget() {
    let (template, _) = chinese_dialogue();
    let mut cues = Vec::new();
    for start in (0..20).map(|i| i * 29000) {
        for cue in &template[..4] {
            cues.push(Cue {
                start: start + cue.start,
                end: start + cue.end,
                text: cue.text.clone(),
            });
        }
    }
    let starts = chinese::windows(&cues, 580.);
    assert_eq!(starts.len(), chinese::ATTEMPTS);
    assert_eq!(starts.first(), Some(&0));
    assert!(starts.last().is_some_and(|&t| t >= 522));
    assert!(starts.windows(2).all(|pair| pair[1] - pair[0] >= SECONDS));
    assert!(chinese::windows(&cues[..8], 86.).is_empty());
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
fn rejects_a_different_cut_without_applying_a_large_correction() {
    let cues = phrases();
    let script = Script::new(&cues);
    let mut clips = recognized([-300, -180]);
    for clip in &mut clips {
        clip.start += 90;
    }
    // Five independent prompts across both clips. The missing line in
    // the second clip would be insufficient evidence to change timestamps.
    clips[1].words.truncate(8);
    assert_eq!(script.compare(&clips), Alignment::Conflict);
    clips[1].words[0].confidence = f64::NAN;
    assert_eq!(script.compare(&clips), Alignment::Inconclusive);
    clips[1].words[0].confidence = 0.95;
    clips[1].start += 2;
    assert_eq!(script.compare(&clips), Alignment::Inconclusive);
    clips[1].start -= 2;
    clips[0].words.truncate(8);
    assert_eq!(script.compare(&clips), Alignment::Inconclusive);

    let mut later = phrases();
    for line in &mut later {
        line.start += 90_000;
        line.end += 90_000;
    }
    let clips = recognized([80, 100]);
    assert_eq!(Script::new(&later).compare(&clips), Alignment::Conflict);
    later[3].text = later[0].text.clone();
    assert_eq!(Script::new(&later).compare(&clips), Alignment::Inconclusive);
}

#[test]
fn distant_matches_need_two_clear_independent_regions() {
    let cues = phrases();
    let script = Script::new(&cues);
    let mut clips = recognized([0, 0]);
    for clip in &mut clips {
        clip.start += 90;
    }
    clips[1].words.truncate(4);
    assert_eq!(script.compare(&clips), Alignment::Inconclusive);
    let mut clips = recognized([0, 0]);
    for clip in &mut clips {
        clip.start += 90;
        for word in &mut clip.words {
            word.confidence = 0.3;
        }
    }
    assert_eq!(script.compare(&clips), Alignment::Inconclusive);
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

// A 35-character line contributes at most 30 letters to the window. Use the
// second line to exercise the 50-letter threshold and the one-second margins.
fn japanese_window(index: u32, tail: usize) -> [Cue; 2] {
    let start = i64::from(index * SECONDS) * 1000;
    let end = start + i64::from(SECONDS) * 1000;
    [
        Cue {
            text: "風が吹いた".repeat(7),
            ..cue(start + 1000, start + 4000)
        },
        Cue {
            text: format!("{} [123!]", "ア".repeat(tail)),
            ..cue(end - 4000, end - 1000)
        },
    ]
}

#[test]
fn japanese_windows_require_complete_samples_and_interior_dialogue() {
    let span = f64::from(SECONDS);
    let mut cues: Vec<_> = (0..4).flat_map(|i| japanese_window(i, 20)).collect();
    cues[0].start -= 1;
    cues[3].end += 1;
    assert_eq!(
        japanese::windows(&cues, 4. * span),
        [2 * SECONDS, 3 * SECONDS]
    );
    assert_eq!(japanese::windows(&cues, 4. * span - 0.001), [2 * SECONDS]);
    let first = japanese_window(0, 20);
    for duration in [3. * span - 0.001, 21600.001, f64::NAN, f64::INFINITY] {
        assert!(japanese::windows(&first, duration).is_empty());
    }
    for duration in [3. * span, 21600.] {
        assert_eq!(japanese::windows(&first, duration), [0]);
    }
}

#[test]
fn japanese_windows_prefer_density_then_the_earliest_sample_in_each_region() {
    // Exactly two complete windows per region. The last has only 49 letters.
    let cues: Vec<_> = [20, 21, 24, 24, 19]
        .into_iter()
        .enumerate()
        .flat_map(|(i, tail)| japanese_window(i as u32, tail))
        .collect();
    assert_eq!(
        japanese::windows(&cues, 20. * f64::from(SECONDS)),
        [SECONDS, 2 * SECONDS]
    );
}

const JAPANESE_DURATION: f64 = (24 * SECONDS) as f64;

fn japanese_dialogue() -> (Vec<Cue>, Vec<Clip>) {
    let mut cues = Vec::new();
    let mut clips = Vec::new();
    for start in [0, 4 * SECONDS, 8 * SECONDS, 12 * SECONDS] {
        let mut words = Vec::new();
        for (onset, text, heard) in [
            (
                4000,
                "青い空だ。今日は少し遠くまで歩いてみよう。",
                "青い空だ",
            ),
            (
                11000,
                "橋を渡る前に、公園の時計を確かめてください。",
                "橋を渡る",
            ),
            (
                18000,
                "夕焼け雲が消えた頃、港の明かりを探そう。",
                "夕焼け雲",
            ),
        ] {
            let at = i64::from(start) * 1000 + onset;
            cues.push(Cue {
                text: text.into(),
                ..cue(at, at + 2000)
            });
            words.push(Word {
                text: heard.into(),
                onset,
                confidence: 0.95,
            });
        }
        clips.push(Clip { start, words });
    }
    (cues, clips)
}

fn japanese_result(cues: &[Cue], clips: &[Clip]) -> Alignment {
    japanese::compare(cues, JAPANESE_DURATION, clips)
}

#[test]
fn japanese_alignment_needs_seven_lines_in_three_well_separated_samples() {
    let (cues, mut clips) = japanese_dialogue();
    let duration = JAPANESE_DURATION;
    assert_eq!(
        japanese::windows(&cues, duration),
        clips.iter().map(|c| c.start).collect::<Vec<_>>()
    );
    clips.truncate(3);
    clips[1].words.truncate(2);
    clips[2].words.truncate(2);
    // Exactly seven lines, with the first and last samples a third of a film apart.
    assert_eq!(japanese_result(&cues, &clips), Alignment::Consistent(0));
    assert_eq!(
        japanese::compare(&cues, duration + 0.001, &clips),
        Alignment::Inconclusive
    );
    clips[0].words.truncate(2);
    // Many overlapping four-letter phrases in one line are still only one vote.
    clips[0].words[0].text = cues[0].text.clone();
    assert_eq!(japanese_result(&cues, &clips), Alignment::Inconclusive);
}

#[test]
fn japanese_alignment_rejects_reused_or_truncated_audio_even_with_enough_hits() {
    let (cues, mut clips) = japanese_dialogue();
    let adjacent = clips[2].start + SECONDS;
    let last = JAPANESE_DURATION as u32 - SECONDS;
    for start in [adjacent, last] {
        clips[3].start = start;
        assert_eq!(japanese_result(&cues, &clips), Alignment::Consistent(0));
    }
    for start in [clips[0].start, adjacent - 1, last + 1] {
        clips[3].start = start;
        assert_eq!(japanese_result(&cues, &clips), Alignment::Inconclusive);
    }
    clips.truncate(3);
    clips.extend((0..8).map(|index| Clip {
        start: adjacent + index * SECONDS,
        words: Vec::new(),
    }));
    assert_eq!(
        japanese_result(&cues, &clips[..10]),
        Alignment::Consistent(0)
    );
    assert_eq!(japanese_result(&cues, &clips), Alignment::Inconclusive);
}

#[test]
fn japanese_alignment_requires_distinct_phrases_on_both_sides() {
    let (mut cues, mut clips) = japanese_dialogue();
    let clips = &mut clips[..3];
    clips[2].words.truncate(2);
    assert_eq!(japanese_result(&cues, clips), Alignment::Consistent(0));
    cues[6].text.push_str("青い空だ");
    assert_eq!(japanese_result(&cues, clips), Alignment::Inconclusive);
    cues[6].text = "青い空だ".into();
    clips[2].words[0].text = "青い空だ、青い空だ".into();
    assert_eq!(japanese_result(&cues, clips), Alignment::Inconclusive);
    for text in ["青い空", "はいはい"] {
        cues[6].text = text.into();
        clips[2].words[0].text = text.into();
        assert_eq!(japanese_result(&cues, clips), Alignment::Inconclusive);
    }
}

#[test]
fn japanese_alignment_filters_unreliable_words_before_counting_regions() {
    let (cues, mut clips) = japanese_dialogue();
    let clips = &mut clips[..3];
    clips[2].words.truncate(2);
    for confidence in [0.2, 1.] {
        clips[2].words[0].confidence = confidence;
        assert_eq!(japanese_result(&cues, clips), Alignment::Consistent(0));
    }
    for confidence in [0.199, 1.001, f64::NAN] {
        clips[2].words[0].confidence = confidence;
        assert_eq!(japanese_result(&cues, clips), Alignment::Inconclusive);
    }
}

// The last region needs both lines. Only a legitimate join of the two
// recognized halves of 青い空だ can establish the first line there.
fn japanese_split_phrase(gap: i64, interruption: Option<(i64, f64)>) -> Alignment {
    let (cues, mut clips) = japanese_dialogue();
    let words = &mut clips[2].words;
    words.truncate(2);
    let onset = words[0].onset;
    words[0].text = "空だ".into();
    if let Some((onset, confidence)) = interruption {
        words.insert(
            0,
            Word {
                text: "違う".into(),
                onset,
                confidence,
            },
        );
    }
    words.insert(
        0,
        Word {
            text: "青い".into(),
            onset: onset - gap,
            confidence: 0.95,
        },
    );
    japanese_result(&cues, &clips[..3])
}

#[test]
fn japanese_phrases_allow_adjacent_subwords_but_not_long_pauses_or_reversed_time() {
    for gap in [0, 150, 1500] {
        assert_eq!(
            japanese_split_phrase(gap, None),
            Alignment::Consistent(0),
            "{gap} ms"
        );
    }
    for gap in [-1, 1501, 4000] {
        assert_eq!(
            japanese_split_phrase(gap, None),
            Alignment::Inconclusive,
            "{gap} ms"
        );
    }
}

#[test]
fn japanese_phrases_cannot_bridge_discarded_words() {
    // The two recognized halves are only 200 ms apart. Filtering the middle
    // word out must not turn previously separated text into a new phrase.
    assert_eq!(japanese_split_phrase(200, None), Alignment::Consistent(0));
    for interruption in [
        (3900, 0.1),
        (3900, f64::NAN),
        (-1, 0.95),
        (i64::from(SECONDS) * 1000 + 1, 0.95),
    ] {
        assert_eq!(
            japanese_split_phrase(200, Some(interruption)),
            Alignment::Inconclusive,
            "{interruption:?}"
        );
    }
}

#[test]
fn japanese_alignment_counts_only_onsets_within_the_cue_margin() {
    let (cues, mut clips) = japanese_dialogue();
    let clips = &mut clips[..3];
    clips[2].words.truncate(2);
    let start = cues[6].start - i64::from(clips[2].start) * 1000;
    let end = cues[6].end - i64::from(clips[2].start) * 1000;
    for onset in [start - 750, end + 750] {
        clips[2].words[0].onset = onset;
        assert_eq!(japanese_result(&cues, clips), Alignment::Consistent(0));
    }
    for onset in [start - 751, end + 751] {
        clips[2].words[0].onset = onset;
        assert_eq!(japanese_result(&cues, clips), Alignment::Inconclusive);
    }
}

#[test]
fn japanese_alignment_rejects_a_late_cut_despite_three_consistent_samples() {
    let (cues, mut clips) = japanese_dialogue();
    for word in &mut clips[3].words {
        word.onset += 2000 + 1500;
    }
    // A 1.5-second gap is ambiguous. Two stronger misses still cannot veto
    // an otherwise corroborated timeline, but the third establishes a conflict.
    for i in 0..3 {
        assert_eq!(japanese_result(&cues, &clips), Alignment::Consistent(0));
        clips[3].words[i].onset += 1;
    }
    assert_eq!(japanese_result(&cues, &clips), Alignment::Conflict);
}

#[test]
fn japanese_adjacent_clips_share_one_vote_for_a_boundary_cue() {
    let (mut cues, mut clips) = japanese_dialogue();
    let boundary = i64::from(SECONDS) * 1000;
    let word = |text: &str, onset| Word {
        text: text.into(),
        onset,
        confidence: 0.95,
    };
    clips[0].words.truncate(2);
    clips[0].words.push(word("旅の記憶", boundary - 500));
    clips[1] = Clip {
        start: SECONDS,
        words: vec![
            word("旅の記憶", 500),
            word("月の光だ", 7000),
            word("星が瞬く", 14000),
        ],
    };
    for (cue, token) in cues[3..6].iter_mut().zip(&clips[1].words) {
        cue.start = boundary + token.onset;
        cue.end = cue.start + 2000;
        cue.text.clone_from(&token.text);
    }
    cues[3].start = boundary - 500;
    clips[2].words.truncate(2);
    // Eight observations, seven different lines over three clips.
    assert_eq!(
        japanese_result(&cues, &clips[..3]),
        Alignment::Consistent(0)
    );
    clips[0].words.remove(1);
    assert_eq!(japanese_result(&cues, &clips[..3]), Alignment::Inconclusive);
    // Even with ample evidence elsewhere, one hit at the start cannot
    // stretch the qualifying span past the required third of the film.
    clips[0].words.remove(0);
    assert_eq!(
        japanese::compare(&cues, 36. * f64::from(SECONDS), &clips),
        Alignment::Inconclusive
    );
    // The weak sample must leave the boundary cue available to its neighbor.
    clips[1].words.truncate(2);
    assert_eq!(japanese_result(&cues, &clips), Alignment::Consistent(0));
}

#[test]
fn japanese_alignment_vetoes_only_corroborated_large_cut_offsets() {
    for shift in [-25, 25] {
        let (cues, mut clips) = japanese_dialogue();
        clips[3].start = clips[3].start.checked_add_signed(shift).unwrap();
        assert_eq!(japanese_result(&cues, &clips), Alignment::Conflict);
        clips[3].words.truncate(2);
        // Additional phrases from one cue cannot turn two matches into three.
        clips[3].words[0].text = cues[9].text.clone();
        assert_eq!(japanese_result(&cues, &clips), Alignment::Consistent(0));
    }
    let (mut cues, mut clips) = japanese_dialogue();
    clips[3].start += 25;
    clips[3].words[2].onset += 2000;
    assert_eq!(japanese_result(&cues, &clips), Alignment::Consistent(0));
    clips[3].words[2].onset -= 2000;
    // The third phrase now points to an opposite, earlier offset.
    cues[11].start += 50000;
    cues[11].end += 50000;
    assert_eq!(japanese_result(&cues, &clips), Alignment::Consistent(0));
}

#[test]
fn japanese_extended_search_preserves_local_matches_and_rejects_ambiguous_vetoes() {
    let (mut cues, mut clips) = japanese_dialogue();
    clips[0].words.truncate(2);
    // The distant duplicate falls outside the original local lookup.
    cues.insert(
        3,
        Cue {
            text: cues[0].text.clone(),
            ..cue(49000, 51000)
        },
    );
    assert_eq!(
        japanese_result(&cues, &clips[..3]),
        Alignment::Consistent(0)
    );
    // A repeat before the matching sample must not appear to be a negative shift.
    clips[2].start = clips[3].start - SECONDS;
    assert_eq!(japanese_result(&cues, &clips), Alignment::Consistent(0));

    let (mut cues, mut clips) = japanese_dialogue();
    clips[3].start += 25;
    let repeated = cues[9].start - 3000;
    cues.insert(
        9,
        Cue {
            text: cues[9].text.clone(),
            ..cue(repeated, repeated + 2000)
        },
    );
    assert_eq!(japanese_result(&cues, &clips), Alignment::Consistent(0));
    clips[2].words.truncate(1);
    assert_eq!(japanese_result(&cues, &clips), Alignment::Inconclusive);
}

#[test]
fn three_independent_zero_peaks_can_confirm_but_never_shift_a_quiet_track() {
    let quiet = |index: usize, delay: i64, level: u8| {
        let mut bytes = sound(&[delay]);
        for frame in bytes.as_chunks_mut::<2>().0 {
            let amplitude = if frame[0] == 0 { 40 } else { level };
            frame.copy_from_slice(&[amplitude, 0]);
        }
        Sample::pcm(WINDOWS[index], &bytes)
    };
    let cues = dialogue();
    let mut samples = [quiet(0, 0, 50), quiet(1, 0, 51), quiet(2, 0, 52)];
    assert_eq!(compare(&samples, &cues), Alignment::Inconclusive);
    assert!(confirms_zero(&samples, &cues));
    assert!(!confirms_zero(&samples[..2], &cues));
    for bad in [
        quiet(2, 1, 52),
        quiet(2, 0, 50),
        quiet(2, 0, 40),
        quiet(0, 0, 53),
        Sample::pcm(WINDOWS[2], &sound(&[-10, 10])),
    ] {
        samples[2] = bad;
        assert!(!confirms_zero(&samples, &cues));
    }
}
