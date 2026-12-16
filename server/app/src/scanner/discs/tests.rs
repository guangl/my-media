#[cfg(target_os = "macos")]
use super::title;
use super::{Extent, Image, Layout, chapter, dvd, dvd_title, playlist};
use std::{collections::BTreeMap, io::Write, path::Path};
#[cfg(target_os = "macos")]
use std::{
    fs::{create_dir_all, read, write},
    process::Command,
};
#[cfg(target_os = "macos")]
use tempfile::tempdir;
use tempfile::tempfile;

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
}

#[test]
fn seeks_in_large_fragmented_layouts() {
    let mut layout = Layout::default();
    for i in 0..20000 {
        layout
            .append(
                &Extent {
                    start: i * 4096,
                    length: 2048,
                }
                .into(),
            )
            .unwrap();
    }
    assert_eq!(layout.parts.len(), 20000);
    assert_eq!(
        layout.range(19999 * 2048 - 1, 2).unwrap().parts[1].start,
        19999 * 4096
    );
    assert!(
        layout
            .append(
                &Extent {
                    start: 5000 * 4096 - 1,
                    length: 2
                }
                .into()
            )
            .is_none()
    );
    assert!(
        layout
            .append(
                &Extent {
                    start: u64::MAX,
                    length: 2
                }
                .into()
            )
            .is_none()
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
        assert!(
            dvd_title(
                &mut Image {
                    file: tempfile().unwrap(),
                    size: 0
                },
                files.clone(),
                1,
                ""
            )
            .is_none()
        );
        files.extend([
            vob("VTS_02_1.VOB", 40, 6),
            vob("VTS_02_2.VOB", 30, 6),
            vob("VTS_03_1.VOB", 50, 10),
        ]);
        let title = dvd_title(
            &mut Image {
                file: tempfile().unwrap(),
                size: 0,
            },
            files,
            1,
            "",
        )
        .unwrap();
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

#[test]
fn separates_interleaved_dvd_angles_by_navigation_cell() {
    let mut ifo = vec![0u8; 4096];
    ifo[..12].copy_from_slice(b"DVDVIDEO-VTS");
    ifo[0xcf] = 1;
    let table = &mut ifo[2048..];
    table[1] = 1;
    table[4..8].copy_from_slice(&2047u32.to_be_bytes());
    table[15] = 16;
    let pgc = &mut table[16..];
    pgc[2] = 1;
    pgc[3] = 2;
    pgc[232..234].copy_from_slice(&236u16.to_be_bytes());
    pgc[234..236].copy_from_slice(&284u16.to_be_bytes());
    for (i, flags) in [0x54, 0xd4].into_iter().enumerate() {
        pgc[236 + i * 24] = flags;
        pgc[259 + i * 24] = 3;
        pgc[285 + i * 4] = 1;
        pgc[287 + i * 4] = (i + 1) as u8;
    }
    let mut file = tempfile().unwrap();
    for id in [1, 2, 1, 2] {
        let mut sector = [0; 2048];
        sector[1024..1028].copy_from_slice(&[0, 0, 1, 0xbf]);
        sector[1030] = 1;
        sector[1056] = 1;
        sector[1058] = id;
        file.write_all(&sector).unwrap();
    }
    let mut image = Image { file, size: 8192 };
    let vobs = Layout::from(Extent {
        start: 0,
        length: 8192,
    });
    for angle in 1..=2 {
        let title = dvd::select(&mut image, &ifo, &vobs, angle).unwrap();
        assert_eq!(title.angles, 2);
        assert_eq!(title.layout.length, 4096);
        assert_eq!(title.layout.parts[0].start, u64::from(angle - 1) * 2048);
        assert_eq!(
            title.layout.parts[1].start,
            title.layout.parts[0].start + 4096
        );
    }
    assert!(dvd::select(&mut image, &ifo, &vobs, 3).is_none());
    ifo[2048 + 16 + 259] = 5;
    assert!(dvd::select(&mut image, &ifo, &vobs, 1).is_none());
    assert!(dvd::select(&mut image, &ifo[..2070], &vobs, 1).is_none());
}

#[test]
fn maps_large_playlists_without_a_fixed_item_limit() {
    let mut data = b"MPLS0200".to_vec();
    data.extend(12u32.to_be_bytes());
    data.extend((6u32 + 160 * 34).to_be_bytes());
    data.extend([0, 0, 0, 160, 0, 0]);
    let mut streams = BTreeMap::new();
    for i in 0..160u64 {
        data.extend(32u16.to_be_bytes());
        let mut item = [0u8; 32];
        item[..9].copy_from_slice(format!("{i:05}M2TS").as_bytes());
        item[19] = 1;
        data.extend(item);
        streams.insert(
            format!("{i:05}.M2TS"),
            Layout::from(Extent {
                start: 8192 + 4096 * i,
                length: 192,
            }),
        );
    }
    let mut file = tempfile().unwrap();
    file.write_all(&data).unwrap();
    let lists = BTreeMap::from([(
        "00001.MPLS".to_owned(),
        Layout::from(Extent {
            start: 0,
            length: data.len() as u64,
        }),
    )]);
    let title = playlist::select(
        &mut Image {
            file,
            size: 1 << 20,
        },
        streams,
        lists,
        BTreeMap::new(),
        1,
        "",
    )
    .unwrap();
    assert_eq!(title.layout.parts.len(), 160);
    assert_eq!(title.layout.length, 160 * 192);
}

#[test]
fn identifies_scrambled_dvd_packs_and_protected_bluray_playlists() {
    let mut file = tempfile().unwrap();
    let mut pack = [0; 2048];
    pack[..4].copy_from_slice(&[0, 0, 1, 0xba]);
    pack[14..18].copy_from_slice(&[0, 0, 1, 0xe0]);
    pack[20] = 0xb0;
    file.write_all(&pack).unwrap();
    let mut image = Image { file, size: 2048 };
    let mut dvd = Layout::from(Extent {
        start: 0,
        length: 2048,
    });
    dvd.dvd(&mut image, 1, &dvd.clone()).unwrap();
    assert!(dvd.native.is_some());
    let mut bd = Layout::default();
    assert!(bd.bluray(true, 1).is_none());
    bd.name = "00021.MPLS".to_owned();
    bd.bluray(true, 1).unwrap();
    assert!(bd.native.is_some());
}
