use super::process::Dialogue;

use crate::media::captions::chinese;

#[test]
fn classifies_bilingual_and_decorated_sidecars_before_translation() {
    for suffix in [
        ".ENG.[繁體中文].ass",
        ".中日双语.jpn.srt",
        ".cmn.vtt",
        ".yue.srt",
    ] {
        assert_eq!(chinese(suffix), "yes", "{suffix}");
    }
    for suffix in [".[Eng].srt", ".(fra).forced.ass", ".deu.srt", ".SPA.vtt"] {
        assert_eq!(chinese(suffix), "no", "{suffix}");
    }
    for suffix in [".srt", ".commentary.ass", ".englishdub.srt", ".unknown.vtt"] {
        assert_eq!(chinese(suffix), "unknown", "{suffix}");
    }
}

#[test]
fn distinguishes_changing_dialogue_from_titles_and_repeated_overlays() {
    let mut dialogue = Dialogue::default();
    for text in [
        "東京放送制作委員会",
        "君のことが好きです",
        "我的青春物語です",
        "我知道",
        "ABC你是不是也来了",
        "区此吧都選經晚人(圖全",
        "我我我我我我我",
    ] {
        assert!(!dialogue.observe(text));
    }
    assert!(dialogue.observe("但 这 种 类 型 很 难 找 吧\n我也想知道啊"));
    assert!(!dialogue.observe("这种类型很难找吧"));
    assert!(dialogue.observe("我們明天再見吧"));
    assert!(dialogue.observe("我也想知道啊"));
}

#[test]
fn accepts_conversational_questions_and_invitations() {
    let mut dialogue = Dialogue::default();
    assert!(dialogue.observe("今天是誰的生日？"));
    assert!(dialogue.observe("大家一起吃飯吧"));
    assert!(dialogue.observe("一切都在我的计划中"));
}
