use super::detected;
use subtitle_core::Cue;

fn lines(count: i64, period: i64, text: &str) -> Vec<Cue> {
    (0..count)
        .map(|i| Cue {
            start: i * period,
            end: (i + 1) * period,
            text: text.into(),
        })
        .collect()
}

fn check(cues: &[Cue], split: usize) -> bool {
    detected(
        &cues[..split],
        cues[split..].iter().map(|c| (c, c.text.as_str())),
    )
}

#[test]
fn catches_a_long_tail_and_shorter_loops_across_boundaries() {
    let mut episode = lines(429, 3000, "正常对白");
    for (i, cue) in episode.iter_mut().take(95).enumerate() {
        cue.text = format!("对白 {i}");
    }
    assert!(check(&episode, 0));
    let mut cues = lines(7, 2100, "请再试一次");
    cues[3].text = "<i>请再试一次！</i>".into();
    assert!(check(&cues, 4));
    assert!(check(&lines(12, 2000, "啊"), 9));
    assert!(check(&lines(24, 300, "Yes"), 23));
}

#[test]
fn preserves_ordinary_refrains_short_reactions_and_simultaneous_overlays() {
    assert!(!check(&lines(5, 3500, "一二三四"), 0));
    assert!(!check(&lines(9, 2500, "好"), 3));
    assert!(!check(&lines(30, 0, "同一条字幕"), 0));
    assert!(!check(&lines(30, 3000, "……"), 0));
    let mut separated = lines(10, 3000, "再来一次");
    for cue in &mut separated[5..] {
        cue.start += 6000;
        cue.end += 6000;
    }
    assert!(!check(&separated, 5));
    let mut different = lines(10, 3000, "This is line 1");
    different[5].text = "This is line 2".into();
    assert!(!check(&different, 5));
}
