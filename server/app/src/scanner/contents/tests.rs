use super::{chapters, natural, parse_cue, text};

#[test]
fn cue_rejects_wrong_source_and_bad_times() {
    let raw = "FILE \"one.flac\" WAVE\n TRACK 01 AUDIO\n TITLE \"Intro\"\n INDEX 01 00:01:15\n";
    let items = parse_cue(raw, "one.flac", 3.).unwrap();
    assert_eq!(items[0]["title"], "Intro");
    assert_eq!(items[0]["startMs"], 1200);
    assert!(parse_cue(raw, "two.flac", 3.).is_err());
    assert!(parse_cue(raw, "one.flac", 1.).is_err());
    for suffix in [
        "TRACK 02 AUDIO",
        "INDEX 01 00:02:00",
        "TRACK 02 AUDIO\nINDEX 01 00:00:00",
        "TRACK 02 AUDIO\nINDEX 01 00:01:75",
        "FILE two.flac WAVE",
    ] {
        assert!(parse_cue(&format!("{raw}{suffix}"), "one.flac", 3.).is_err());
    }
}

#[test]
fn duplicate_chapter_numbers_stay_in_their_volumes() {
    let rows = chapters("第一卷\n第一章 雨\n他翻回第一章。\n第二卷\n第一章 晴").unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["group"], "第一卷");
    assert_eq!(rows[1]["group"], "第二卷");
    assert_eq!(rows[1]["line"], 5);
    assert_eq!(chapters("正文").unwrap()[0]["title"], "全文");
}

#[test]
fn text_limits_and_encodings() {
    assert!(text(&b"1234"[..], 3).is_err());
    assert!(text(&b"a\0b"[..], 20).is_err());
    assert_eq!(text(&[0xff, 0xfe, 0x41, 0][..], 10).unwrap(), "A");
    assert_eq!(text(&[0xd6, 0xd0, 0xce, 0xc4][..], 10).unwrap(), "中文");
    assert!(natural("2/10.jpg") < natural("10/1.jpg"));
}
