use super::super::{private::private_code, private_intake_stem};
use std::path::Path;
// Adapted for MyMedia from guangl/collect-metadata 4552833 (Apache-2.0).
use super::{DirectoryName, classify_paths, preview_folder};
use crate::metadata::harvest::providers::media::MediaKind;
#[test]
fn groups_episodes_and_versions_while_preserving_release_identifiers() {
    let paths = [
        "Media/Dark (2017)/Season 01/S01E01.mkv",
        "Media/Dark (2017)/Season 02/Some Episode S02E01.MKV",
        "Media/films/Parasite.2019.2160p.BluRay.mkv",
        "Media/films/Parasite (2019) [1080p].mp4",
        "Media/films/Blade.Runner.2049.2017.1080p.mkv",
        "Media/films/[tmdb-550].mp4",
        "Media/films/Example [tmdbid=550].mp4",
        "Media/films/[bangumi-160209].mkv",
        "Media/星际牛仔 [bangumi-253]/Season 01/S01E02.mkv",
        "Media/av/[Release] ssis-001-C.mkv",
        "Media/av/SSIS001.mp4",
        "Media/av/FC2-PPV-1234567.mp4",
        "Media/movie.nfo",
        "Media/films/Parasite.sample.mkv",
        "Media/films/123.mp4",
    ]
    .map(str::to_owned)
    .to_vec();
    let (items, info) = classify_paths(paths).unwrap();
    let get = |query| items.iter().find(|item| item.query == query).unwrap();
    assert_eq!(info.works, 8);
    assert_eq!(info.files, 12);
    assert_eq!(info.skipped, 3);
    assert_eq!(get("Dark (2017)").kind, MediaKind::Series);
    assert_eq!(get("Dark (2017)").source_files.len(), 2);
    assert_eq!(get("Parasite (2019)").kind, MediaKind::Movie);
    assert_eq!(get("Parasite (2019)").source_files.len(), 2);
    assert_eq!(get("Blade Runner 2049 (2017)").kind, MediaKind::Movie);
    assert_eq!(get("tmdb:550").kind, MediaKind::Movie);
    assert_eq!(get("bangumi:160209").kind, MediaKind::Movie);
    assert_eq!(get("bangumi:253").kind, MediaKind::Series);
    assert_eq!(get("SSIS-001").source_files.len(), 2);
    assert_eq!(get("FC2-PPV-1234567").kind, MediaKind::Av);
    assert_eq!(info.unrecognized, ["Media/films/123.mp4"]);
}

#[test]
fn recognizes_special_av_formats_in_files_and_directories() {
    let identify = |dir, stem| DirectoryName::from_parts(&[dir]).identify(&[dir], stem);
    for (dir, stem, expected) in [
        ("AV", "ABP-123.1080p", "ABP-123"),
        ("AV", "010124_123.1080p", "010124-123"),
        ("AV", "300mium001-1080p", "300MIUM-001"),
        ("AV", "[Release] ＦＣ２ ＰＰＶ 1234567", "FC2-PPV-1234567"),
        ("AV", "Brazzers.24.01.31.1080p", "BRAZZERS-24-01-31"),
        ("AV", "md001", "MD-001"),
        ("AV", "rj123456-1080p", "RJ-123456"),
        ("My Wife 0123", "video", "MYWIFE-0123"),
    ] {
        assert_eq!(identify(dir, stem), Some((MediaKind::Av, expected.into())));
    }
    for stem in [
        "2024-01-31",
        "999999-123",
        "FC2PPV1234567extra",
        "Brazzers.24.99.99",
    ] {
        assert!(!matches!(
            identify("movies", stem),
            Some((MediaKind::Av, _))
        ));
    }
    assert_eq!(
        identify("Show", "RJ123456 S01E01"),
        Some((MediaKind::Series, "RJ123456".into()))
    );
    let preview = preview_folder(vec![
        "AV/FC2_1234567.mkv".into(),
        "AV/FC2-PPV-1234567.mp4".into(),
    ])
    .unwrap();
    assert_eq!(preview.works.len(), 1);
    assert_eq!(preview.works[0].file_count, 2);
}

#[test]
fn season_files_override_directory_ids_and_fall_back_in_generic_directories() {
    let paths = [
        "Media/Show [tmdb-123]/Specials/S00E01.mkv",
        "Media/Show [tmdb-123]/Specials/S00E02 [bangumi-456].mkv",
        "Media/TV/Season 01/Other Show S01E01.mkv",
        "Media/TV/Season 01/Other Show S01E02.mkv",
        "Media/TV/Season 01/S01E03.mkv",
    ];
    let (items, info) = classify_paths(paths.map(String::from).into()).unwrap();
    let groups: Vec<_> = items
        .iter()
        .map(|item| (item.query.as_str(), item.kind, item.source_files.len()))
        .collect();
    assert_eq!(
        groups,
        [
            ("tmdb:123", MediaKind::Series, 1),
            ("bangumi:456", MediaKind::Series, 1),
            ("Other Show", MediaKind::Series, 2),
        ]
    );
    assert_eq!(info.unrecognized, [paths[4]]);
}

#[test]
fn rejects_paths_outside_selected_folder() {
    for path in [
        "/etc/file.mp4",
        "C:\\Users\\movie.mkv",
        "Media/../movie.mkv",
    ] {
        assert!(classify_paths(vec![path.into()]).is_err());
    }
}

#[test]
fn keeps_the_title_in_bracketed_animated_movie_releases() {
    let paths = [
        "动画电影/[字幕组][你的名字。][2016][1080p][HEVC][简繁内封].mkv",
        "动画电影/【字幕组】你的名字。 (2016)【1080p】.mp4",
        "动画电影/[天气之子] (2019) [BDRip].mkv",
        "动画电影/[红辣椒].mkv",
        "动画电影/[字幕组] 2001 A Space Odyssey (1968) [1080p].mkv",
        "动画电影/[HEVC][1080p].mkv",
    ]
    .map(str::to_owned)
    .to_vec();
    let (items, info) = classify_paths(paths).unwrap();
    assert_eq!(info.unrecognized, ["动画电影/[HEVC][1080p].mkv"]);
    assert_eq!(info.works, 4);
    assert_eq!(info.files, 5);
    for (query, files) in [
        ("你的名字。 (2016)", 2),
        ("天气之子 (2019)", 1),
        ("红辣椒", 1),
        ("2001 A Space Odyssey (1968)", 1),
    ] {
        let item = items.iter().find(|item| item.query == query).unwrap();
        assert_eq!(item.kind, MediaKind::Movie);
        assert_eq!(item.source_files.len(), files);
    }
}

#[test]
fn sends_only_the_private_identifier() {
    assert_eq!(
        private_code(Path::new("/videos/XYZ-432/snos-489-CD1.mp4")).as_deref(),
        Some("SNOS-489")
    );
    assert_eq!(
        private_code(Path::new("/videos/XYZ-432/part.mkv")).as_deref(),
        Some("XYZ-432")
    );
    assert_eq!(private_code(Path::new("/videos/Title-2025.mp4")), None);
}

#[test]
fn extracts_unique_private_numbers_inside_noisy_names() {
    for (name, expected) in [
        ("[example.test]@abc-001_[4K]", "ABC-001"),
        ("字幕【ＡＢＣ－１２３】CD1", "ABC-123"),
        ("[HD] abc123 [ABC_123]", "ABC-123"),
        ("[tag] (FC2-PPV-123456) [4K]", "FC2-PPV-123456"),
        ("Title-2025 ABC-123 HEVC-265", "ABC-123"),
    ] {
        let path = format!("/videos/XYZ-432/{name}.mkv");
        assert_eq!(
            private_code(Path::new(&path)).as_deref(),
            Some(expected),
            "{name}"
        );
    }
    assert_eq!(
        private_code(Path::new("/videos/XYZ-432/ABC-123 DEF-456.mkv")),
        None
    );
    assert_eq!(
        private_code(Path::new("/videos/[example.test]@1080p HEVC-265.mkv")),
        None
    );
    assert_eq!(
        private_intake_stem(Path::new("/videos/XYZ-432/[tag]@ABC-123.mkv")).as_deref(),
        Some("[tag]@ABC-123")
    );
}

#[test]
fn flattening_preserves_the_only_source_of_a_catalog_number() {
    let stem = private_intake_stem(Path::new("/videos/XYZ-432/part.mkv")).unwrap();
    assert_eq!(stem, "XYZ-432 part");
    assert_eq!(
        private_code(Path::new(&format!("/videos/{stem}.mkv"))).as_deref(),
        Some("XYZ-432")
    );
}

#[test]
fn flat_private_names_keep_parts_and_require_a_unique_number() {
    for (file, expected) in [
        ("@SONE-221_[4K].mkv", "SONE-221"),
        ("SNOS-450-4k.mp4", "SNOS-450"),
        ("[example.test]@ABC-123-C.1080p (2160P).mp4", "ABC-123-C"),
        ("ABC-123-CD1[8K].mkv", "ABC-123-CD1"),
        ("ABC-123-4K-C.mkv", "ABC-123-4K-C"),
        ("@ABC-123 XYZ-432-4k.mkv", "@ABC-123 XYZ-432-4k"),
        ("ABC-123 (2024) [tmdbid=12345].mp4", "ABC-123"),
        ("ABC-123_2024-06-11_4K.mp4", "ABC-123"),
        ("@Clip-4k.mp4", "@Clip-4k"),
    ] {
        assert_eq!(
            private_intake_stem(Path::new(file)).as_deref(),
            Some(expected),
            "{file}"
        );
    }
}
