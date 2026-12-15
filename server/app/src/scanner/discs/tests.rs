#[cfg(target_os = "macos")]
use super::title;
use super::{Extent, chapter};
use std::path::Path;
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
    let feature = title(path.to_str().unwrap()).await.unwrap();
    let mut image = read(&path).unwrap();
    assert_eq!(
        &image[feature.start as usize..][..feature.length as usize],
        video
    );
    image[256 * 2048 + 16] ^= 1;
    write(&path, image).unwrap();
    assert!(title(path.to_str().unwrap()).await.is_none());
}
