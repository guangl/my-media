use super::assess;
use super::naming::{component, expand, validate_template};
use serde_json::json;
#[test]
fn recommends_only_comparable_intact_duplicates() {
    let low = json!({"id":"a","path":"a.mp4","problem":"","info":{"width":1280,"height":720,"duration":120}});
    let high = json!({"id":"b","path":"b.mp4","problem":"","info":{"width":1920,"height":1080,"duration":121}});
    let compare = |peer| {
        let mut group = json!({"kind":"related","files":[low,peer]});
        assess(&mut group);
        group["recommendation"].clone()
    };
    assert_eq!(
        compare(high.clone()),
        json!({"id":"b","reason":"resolution"})
    );
    let mut broken = high.clone();
    broken["problem"] = json!("损坏");
    assert_eq!(compare(broken), json!({"id":"a","reason":"integrity"}));
    for (key, value) in [
        ("path", json!("Film.Director's.Cut.mp4")),
        ("info", json!(null)),
        ("info", low["info"].clone()),
    ] {
        let mut peer = high.clone();
        peer[key] = value;
        assert!(compare(peer).is_null());
    }
    let mut group = json!({"kind":"exact","files":[low,high]});
    assess(&mut group);
    assert!(group["recommendation"].is_null());
    let mut peer = high;
    peer["info"]["duration"] = json!(121.01);
    assert!(compare(peer).is_null());
}

#[test]
fn explains_decisive_quality_and_avoids_cross_codec_bitrate_ranking() {
    let a = json!({"id":"a","problem":"","bytes":"100","info":{"width":1920,"height":1080,"duration":120,"video":"hevc"}});
    for (field, value, reason) in [
        ("hdr", json!("yes"), "hdr"),
        ("chinese", json!("yes"), "chinese_subtitles"),
        (
            "tracks",
            json!([{"kind":"audio","codec":"flac","channels":6}]),
            "lossless",
        ),
        ("video", json!("hevc"), "average_bitrate"),
        ("video", json!("h264"), ""),
    ] {
        let mut b = a.clone();
        b["id"] = json!("b");
        b["bytes"] = json!("80000000");
        b["info"][field] = value;
        let mut group = json!({"kind":"sample","files":[a,b]});
        assess(&mut group);
        if reason.is_empty() {
            assert!(group["recommendation"].is_null());
        } else {
            assert_eq!(group["recommendation"], json!({"id":"b","reason":reason}));
        }
    }
}

#[test]
fn counts_distinct_known_audio_languages_and_requires_dimensions() {
    let info = json!({"width":1280,"height":720,"duration":90});
    let files = [["jpn", "eng"], ["jpn", "jpn"], ["eng", "und"]].map(|languages| {
        let mut file = json!({"id":languages.join("-"),"problem":"","info":info});
        file["info"]["tracks"] =
            json!(languages.map(|language| json!({"kind":"audio","language":language})));
        file
    });
    let mut group = json!({"kind":"related","files":files});
    assess(&mut group);
    assert_eq!(
        group["recommendation"],
        json!({"id":"jpn-eng","reason":"audio_languages"})
    );
    let mut unknown = json!({"kind":"related","files":files});
    unknown["files"][1]["info"]["width"] = json!(0);
    assess(&mut unknown);
    assert!(unknown["recommendation"].is_null());
}

#[test]
fn keeps_template_syntax_separate_from_metadata() {
    for bad in [
        "",
        "{flat}{title}/file",
        "../{title}",
        "{title}/{bad}",
        "{title}{",
        "{title}}",
        "{title}}{tags}",
    ] {
        assert!(validate_template(bad).is_err(), "{bad}");
    }
    assert!(validate_template("{title}/{season}/{episode}").is_ok());
    assert_eq!(expand("{title} (HD)", |_| "{year}").unwrap(), "{year} (HD)");
    for bad in ["", "..", "/tmp", "a\\b", "a\n", "a/b"] {
        assert!(component(bad).is_err());
    }
}
