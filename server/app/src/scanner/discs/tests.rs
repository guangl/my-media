use super::{Extent, chapter};
use std::path::Path;

#[test]
fn excludes_menus_and_unrelated_files_from_disc_order() {
    for (path, season, episode) in [
        ("/Movie/BDMV/STREAM/00000.m2ts", "1", "1"),
        ("/Movie/video_ts/vts_03_2.VOB", "3", "2"),
    ] {
        let row = chapter(Path::new(path)).unwrap();
        assert_eq!(
            (row.0.as_str(), row.1.as_str(), row.2.as_str()),
            ("Movie", season, episode)
        );
    }
    for path in [
        "/Movie/VIDEO_TS/VTS_01_0.VOB",
        "/Movie/VIDEO_TS/VIDEO_TS.VOB",
        "/Movie/STREAM/00001.m2ts",
    ] {
        assert!(chapter(Path::new(path)).is_none());
    }
}

#[test]
fn rejects_conflicting_or_out_of_bounds_extents() {
    let mut record = [0; 34];
    record[2] = 1;
    record[9] = 1;
    record[10] = 4;
    record[17] = 4;
    assert_eq!(
        Extent::parse(&record, 2052),
        Some(Extent {
            start: 2048,
            length: 4
        })
    );
    assert!(Extent::parse(&record, 2051).is_none());
    record[17] = 5;
    assert!(Extent::parse(&record, 2053).is_none());
}
