use media_organizer_core::naming::expand;
use media_probe_core::hdr_format;
use metadata_core::{OutputOptions, nfo::work_xml};
use metadata_providers::refresh::Job;
use mymedia_subscriptions::{Sources, discovery::Query};
use serde_json::json;
use subscription_core::anime_reference;
use subtitle_core::{parse, render_text};
use translation_core::classify;

fn main() {
    let film = Job::new("movie", "Moon", "zh-CN");
    let title = &film.series;
    let nfo = work_xml(
        &json!({"fields": {"title": title}}),
        &OutputOptions::default(),
        &[],
    );
    assert!(nfo.contains("<title>Moon</title>"));
    let name = expand("{title} ({year})", |key| {
        if key == "title" { title } else { "2009" }
    })
    .unwrap();
    assert_eq!(name, "Moon (2009)");
    assert_eq!(hdr_format(&json!({"color_transfer":"arib-std-b67"})), "HLG");
    let show = json!({"title": "Film [tmdbid=42]"});
    assert_eq!(anime_reference(&show).as_deref(), Some("tmdb:42"));
    let labels = Query::Labels.run(Sources::default()).unwrap();
    assert_eq!(labels.as_array().unwrap().len(), 2);
    let cues = parse(b"1\n00:00:01,000 --> 00:00:02,000\nHello").unwrap();
    let text = render_text(&cues, 5.0, 500).unwrap();
    assert!(text.contains("00:00:01,500 --> 00:00:02,500"));
    assert!(classify(503, "http", "translation", None, true, false).retryable);
    assert!(!classify(401, "http", "translation", None, true, false).retryable);
    println!("{name} · {labels}");
}
