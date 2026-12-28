use super::{
    opensubtitles::{candidate, fingerprint, trusted},
    process::Dialogue,
};
use reqwest::Url;
use serde_json::json;
use std::io::Write;
use tempfile::NamedTempFile;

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

#[tokio::test]
async fn matches_only_exact_single_file_subtitles() {
    let mut file = NamedTempFile::new().unwrap();
    assert!(fingerprint(file.path()).await.unwrap().is_none());
    let mut data = vec![0; 196608];
    data[0] = 3;
    data[65536] = 55;
    data[196600] = 4;
    file.write_all(&data).unwrap();
    assert_eq!(
        fingerprint(file.path()).await.unwrap(),
        Some(("0000000000030007".into(), 196608))
    );
    let item = |id, lang, exact| json!({"attributes":{"moviehash_match":exact,"language":lang,"files":[{"file_id":id}]}});
    let mut reply = json!({"data":[item(1,"zh",false),item(2,"en",true),item(3,"ja",true)]});
    assert_eq!(candidate(&reply, "zh-CN"), Some((3, false)));
    assert_eq!(candidate(&reply, "en-US"), Some((2, true)));
    assert_eq!(candidate(&reply, "ja-JP"), Some((3, true)));
    reply["data"][0]["attributes"]["moviehash_match"] = json!(true);
    assert_eq!(candidate(&reply, "zh-CN"), Some((1, true)));
    reply["data"][0]["attributes"]["files"] = json!([{"file_id":1},{"file_id":3}]);
    assert_eq!(candidate(&reply, "zh-CN"), Some((3, false)));
    assert!(trusted(
        &Url::parse("https://dl.opensubtitles.org/file").unwrap()
    ));
    for link in [
        "http://dl.opensubtitles.org/file",
        "https://fakeopensubtitles.com/x",
        "https://opensubtitles.com@127.0.0.1/x",
    ] {
        assert!(!trusted(&Url::parse(link).unwrap()));
    }
}
