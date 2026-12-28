use super::{
    progress::{identity, suspend, take},
    same_markup,
};
use subtitle_core::Cue;

#[test]
fn resumes_only_the_same_input_and_restores_original_translation_pairs() {
    let mut cues: Vec<_> = (0..14)
        .map(|i| Cue {
            text: format!("line {i}"),
            start: i * 1000,
            end: i * 1000 + 900,
        })
        .collect();
    let endpoint: [&[u8]; 4] = [b"url", b"token", b"", b""];
    let key = identity("id", "v1", "zh-TW", endpoint, &cues);
    for other in [
        identity("id2", "v1", "zh-TW", endpoint, &cues),
        identity("id", "v2", "zh-TW", endpoint, &cues),
        identity("id", "v1", "zh-CN", endpoint, &cues),
        identity("id", "v1", "zh-TW", [b"url", b"changed", b"", b""], &cues),
        identity(
            "id",
            "v1",
            "zh-TW",
            [b"url", b"token", b"alt", b"alt-key"],
            &cues,
        ),
        identity("id", "v1", "zh-TW", endpoint, &cues[..13]),
    ] {
        assert_ne!(key, other);
    }
    cues[13].text.push('!');
    assert_ne!(key, identity("id", "v1", "zh-TW", endpoint, &cues));
    cues[13].text.pop();
    let translated: Vec<_> = (0..12)
        .map(|i| Cue {
            text: format!("第{i}行"),
            start: 0,
            end: 1,
        })
        .collect();
    suspend(key, &translated, false);
    let mut context = Vec::new();
    assert_eq!(
        take(key).unwrap().restore(&mut cues, &mut context),
        (12, false)
    );
    assert!(take(key).is_none());
    assert_eq!(context.len(), 3);
    assert_eq!(context[0], ("line 9".into(), "第9行".into()));
    assert_eq!(cues[11].text, "第11行");
    assert_eq!(cues[12].text, "line 12");
    assert_eq!(cues[11].start, 11000);
}

#[test]
fn checks_html_and_ass_markup_in_order() {
    assert!(same_markup(r"{\an8}<i>Hello</i>", r"{\an8}<i>你好</i>"));
    assert!(!same_markup(r"{\an8}<i>Hello</i>", r"<i>{\an8}你好</i>"));
    assert!(!same_markup(r"{\an8}Hello", r"{\an9}你好"));
    assert!(!same_markup("<i>Hello</i>", "你好"));
}
