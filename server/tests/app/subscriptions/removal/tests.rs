use super::{Metadata, Source};
use serde_json::json;
use std::path::Path;

fn source(metadata: &Metadata) -> Source<'_> {
    Source {
        metadata,
        path: Path::new("/root/A [tmdbid=42]/A.S02E03 [bangumiid=7].mkv"),
        root: Path::new("/root"),
        season: "02",
        episode: "03",
        fingerprint: "1:2:3:4:5:6:7:0",
    }
}

#[test]
fn sends_only_library_hints_and_a_stable_fingerprint_prefix() {
    let meta = Metadata {
        kind: "series".into(),
        ..Default::default()
    };
    let row = source(&meta);
    assert_eq!(
        row.hints(),
        json!({"kind":"series","provider":"","external_id":"","season":"02","episode":"03","prefix":"1:2:3:4:5:","tmdb":"42","bangumi":"7"})
    );
    let unmatched = Source {
        path: Path::new("/other/Private Name [tmdbid=123]"),
        fingerprint: "invalid",
        ..row
    };
    assert_eq!(unmatched.hints()["prefix"], "");
    assert_eq!(unmatched.hints()["tmdb"], "");
}
