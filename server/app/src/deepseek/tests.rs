use super::{same_markup, translations};

#[test]
fn preserves_cue_order_and_rejects_missing_or_unsafe_lines() {
    assert_eq!(
        translations(r#"{"1":" 再见 ","0":"你好"}"#, 2, true).unwrap(),
        ["你好", "再见"]
    );
    for bad in [
        r#"{"1":"错位"}"#,
        r#"{"0":""}"#,
        r#"{"0":"A\nB"}"#,
        r#"{"0":"-->"}"#,
        r#"{"0":"a","1":"b"}"#,
        r#"{"0":null}"#,
    ] {
        assert!(translations(bad, 1, true).is_none());
    }
    assert_eq!(translations(r#"{"0":"A\nB"}"#, 1, false).unwrap(), ["A\nB"]);
}

#[test]
fn checks_html_and_ass_markup_in_order() {
    assert!(same_markup(r"{\an8}<i>Hello</i>", r"{\an8}<i>你好</i>"));
    assert!(!same_markup(r"{\an8}Hello", r"{\an9}你好"));
    assert!(!same_markup("<i>Hello</i>", "你好"));
}
