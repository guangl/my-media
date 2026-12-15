#[cfg(target_os = "macos")]
use super::title;
use super::{Extent, Layout, chapter, dvd_title};
use std::{collections::BTreeMap, path::Path};
#[cfg(target_os = "macos")]
use std::{
    fs::{create_dir_all, read, write},
    process::Command,
};
#[cfg(target_os = "macos")]
use tempfile::tempdir;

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

#[cfg(target_os = "macos")]
#[tokio::test]
async fn reads_pure_udf_from_macos_without_mounting() {
    let tmp = tempdir().unwrap();
    let source = tmp.path().join("src");
    let folder = source.join("BDMV/STREAM");
    create_dir_all(&folder).unwrap();
    let video = vec![42; 5123];
    write(folder.join("00000.M2TS"), [1; 33]).unwrap();
    write(folder.join("00001.M2TS"), &video).unwrap();
    let path = tmp.path().join("movie.iso");
    assert!(
        Command::new("hdiutil")
            .args(["makehybrid", "-quiet", "-udf", "-o"])
            .arg(&path)
            .arg(source)
            .status()
            .unwrap()
            .success()
    );
    let feature = title(path.to_str().unwrap(), 1).await.unwrap();
    let mut image = read(&path).unwrap();
    assert_eq!(
        &image[feature.layout.parts[0].start as usize..][..feature.layout.length as usize],
        video
    );
    image[256 * 2048 + 16] ^= 1;
    write(&path, image).unwrap();
    assert!(title(path.to_str().unwrap(), 1).await.is_none());
}

#[test]
fn maps_cross_fragment_ranges_without_leaking_gaps() {
    let mut layout = Layout::from(Extent {
        start: 40,
        length: 6,
    });
    layout
        .append(
            &Extent {
                start: 10,
                length: 5,
            }
            .into(),
        )
        .unwrap();
    layout
        .append(
            &Extent {
                start: 15,
                length: 1,
            }
            .into(),
        )
        .unwrap();
    assert_eq!(layout.length, 12);
    assert_eq!(
        layout.range(4, 5).unwrap().parts,
        vec![
            Extent {
                start: 44,
                length: 2
            },
            Extent {
                start: 10,
                length: 3
            }
        ]
    );
    assert!(layout.range(7, 6).is_none());
    assert!(layout.range(u64::MAX, 1).is_none());
    assert!(
        layout
            .append(
                &Extent {
                    start: 15,
                    length: 2
                }
                .into()
            )
            .is_none()
    );
    assert!(layout.input("/disc/a|b.iso").is_none());
    assert_eq!(
        layout.input("/disc/movie.iso").unwrap(),
        "concat:subfile,,start,40,end,46,,:/disc/movie.iso|subfile,,start,10,end,16,,:/disc/movie.iso"
    );
}

#[test]
fn selects_largest_complete_dvd_title_even_when_larger_sets_are_broken() {
    let vob = |name: &str, start, length| (name.to_owned(), Layout::from(Extent { start, length }));
    for broken in [
        vec![vob("VTS_01_2.VOB", 0, 20)],
        vec![vob("VTS_01_1.VOB", 0, 10), vob("VTS_01_3.VOB", 10, 10)],
        vec![vob("VTS_01_1.VOB", 0, 10), vob("VTS_01_2.VOB", 9, 10)],
    ] {
        let mut files = BTreeMap::from_iter(broken);
        assert!(dvd_title(files.clone(), 1).is_none());
        files.extend([
            vob("VTS_02_1.VOB", 40, 6),
            vob("VTS_02_2.VOB", 30, 6),
            vob("VTS_03_1.VOB", 50, 10),
        ]);
        let title = dvd_title(files, 1).unwrap();
        assert_eq!(title.layout.length, 12);
        assert_eq!(
            title.layout.parts,
            [
                Extent {
                    start: 40,
                    length: 6
                },
                Extent {
                    start: 30,
                    length: 6
                }
            ]
        );
    }
}
