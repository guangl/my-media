use super::{Reply, Request, same_markup};
use serde_json::json;

#[test]
fn checks_html_and_ass_markup_in_order() {
    assert!(same_markup(r"{\an8}<i>Hello</i>", r"{\an8}<i>你好</i>"));
    assert!(!same_markup(r"{\an8}Hello", r"{\an9}你好"));
    assert!(!same_markup("<i>Hello</i>", "你好"));
}

#[test]
fn preserves_metadata_and_subtitle_wire_formats() {
    for value in [
        json!({"target_language":"zh-CN", "texts":["Home"], "fields":["title"]}),
        json!({"target_language":"zh", "texts":["Yes"], "subtitle":true,
            "context":{"previous":[["Ready?", "准备好了吗？"]],"next":["Go!"]}}),
    ] {
        let request: Request = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(request).unwrap(), value);
    }
    let legacy: Reply<Option<String>> =
        serde_json::from_value(json!({"translations":[null, "家"]})).unwrap();
    assert_eq!(legacy.translations, [None, Some("家".into())]);
    assert!(!legacy.proofread);
    assert!(serde_json::from_value::<Reply>(json!({"translations":[null]})).is_err());
}
