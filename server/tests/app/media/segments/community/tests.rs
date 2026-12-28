use super::Identity;

#[test]
fn folder_ids_respect_library_boundaries_and_existing_matches() {
    let mut ids = Identity {
        root: "/media/[tmdb-123]/Shows".into(),
        path: "/media/[tmdb-123]/Shows/Series {IMDBid=tt1234567} [tvdb-99]/S01/episode.mkv".into(),
        tvdb: "44".into(),
        ..Default::default()
    };
    ids.folder_tags();
    assert_eq!(ids.imdb, "tt1234567");
    assert_eq!(ids.tvdb, "44");
    ids.path = "/media/[tmdb-123]/Shows/episode.mkv".into();
    ids.folder_tags();
    for xml in [
        "<tvshow>",
        "<movie><tmdbid>13</tmdbid></movie>",
        "<tvshow><tvdbid>45</tvdbid><tmdbid>12</tmdbid></tvshow>",
    ] {
        ids.nfo(xml);
        assert!(ids.tmdb.is_empty());
    }
}
