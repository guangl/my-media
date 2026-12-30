#[cfg(target_os = "macos")]
use super::title;
use super::{Extent, Image, Layout, dvd, dvd_title, playlist, udf};
use std::{collections::BTreeMap, io::Write, os::unix::fs::FileExt};
#[cfg(target_os = "macos")]
use std::{
    fs::{create_dir_all, read, write},
    process::Command,
};
#[cfg(target_os = "macos")]
use tempfile::tempdir;
use tempfile::tempfile;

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
    for (offset, byte) in [
        (0, 0),
        (2049, 0),
        (2063, 15),
        (2064 + 233, 235),
        (2064 + 236, 0xd4),
        (2064 + 234, 0),
        (2064 + 287, 3),
    ] {
        let mut broken = ifo.clone();
        broken[offset] = byte;
        assert!(
            dvd::select(&mut image, &broken, &vobs, 1).is_none(),
            "offset {offset}"
        );
    }
    let mut inconsistent = ifo.clone();
    let chain = &mut inconsistent[2064..];
    chain[3] = 5;
    for (i, flags) in [0x50, 0xd0, 0x50, 0x90, 0xd0].into_iter().enumerate() {
        let cell = &mut chain[236 + 24 * i..][..24];
        cell.fill(0);
        cell[0] = flags;
        cell[11] = (i / 2) as u8;
        cell[23] = (i / 2) as u8;
    }
    assert!(dvd::select(&mut image, &inconsistent, &vobs, 1).is_none());
    image.file.write_all_at(&[4], 1042).unwrap();
    assert!(dvd::select(&mut image, &ifo, &vobs, 1).is_none());
    image.file.write_all_at(&[0], 1030).unwrap();
    assert!(dvd::select(&mut image, &ifo, &vobs, 1).is_none());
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

#[test]
fn rejects_inconsistent_bluray_angles_and_clip_indexes() {
    let mut list = vec![0u8; 68];
    list[..8].copy_from_slice(b"MPLS0200");
    list[11] = 12;
    list[15] = 52;
    list[19] = 1;
    list[23] = 44;
    list[24..33].copy_from_slice(b"00001M2TS");
    list[34] = 16;
    list[38] = 1;
    list[42] = 2;
    list[56] = 2;
    list[58..67].copy_from_slice(b"00002M2TS");

    let mut info = vec![0u8; 144];
    info[..8].copy_from_slice(b"HDMV0200");
    info[11] = 64;
    info[19] = 96;
    info[59] = 4;
    info[67] = 22;
    info[69] = 1;
    info[74] = 1;
    info[88] = 3;
    info[99] = 44;
    info[101] = 1;
    info[103] = 1;
    info[104..106].copy_from_slice(&[0x10, 0x11]);
    info[109] = 8;
    info[111] = 2;
    info[115] = 14;
    info[119] = 20;
    info[128..132].copy_from_slice(&(1u32 << 14).to_be_bytes());
    info[136..140].copy_from_slice(&((1u32 << 17) | 1).to_be_bytes());
    info[140..144].copy_from_slice(&((2u32 << 17) | 3).to_be_bytes());
    let select = |list: &[u8], info: &[u8], angle, choice: &str| {
        let file = tempfile().unwrap();
        file.write_all_at(list, 0).unwrap();
        file.write_all_at(info, 256).unwrap();
        let entry = |start, length| Layout::from(Extent { start, length });
        let lists = BTreeMap::from([
            ("bad.MPLS".into(), entry(0, 1)),
            ("00001.MPLS".into(), entry(0, list.len() as u64)),
            ("00002.MPLS".into(), entry(0, list.len() as u64)),
        ]);
        let streams = BTreeMap::from([
            ("00001.M2TS".into(), entry(1024, 4 * 192)),
            ("00002.M2TS".into(), entry(2048, 4 * 192)),
        ]);
        let indexes = BTreeMap::from([
            ("00001.CLPI".into(), entry(256, info.len() as u64)),
            ("00002.CLPI".into(), entry(256, info.len() as u64)),
        ]);
        file.set_len(4096).unwrap();
        playlist::select(
            &mut Image { file, size: 4096 },
            streams,
            lists,
            indexes,
            angle,
            choice,
        )
    };
    let first = select(&list, &info, 1, "").unwrap();
    assert_eq!(
        first.layout.parts,
        [Extent {
            start: 1216,
            length: 384
        }]
    );
    assert_eq!(first.alternatives, ["00002.MPLS"]);
    let second = select(&list, &info, 2, "00002.MPLS").unwrap();
    assert_eq!(
        second.layout.parts,
        [Extent {
            start: 2240,
            length: 384
        }]
    );
    assert!(select(&list, &info, 1, "00001.MPLS").is_none());
    assert!(select(&list, &info, 3, "").is_none());
    for (offset, byte) in [
        (0, 0),
        (19, 0),
        (23, 31),
        (24, b'X'),
        (42, 1),
        (56, 1),
        (56, 10),
    ] {
        let mut broken = list.clone();
        broken[offset] = byte;
        assert!(
            select(&broken, &info, 1, "").is_none(),
            "playlist offset {offset}"
        );
    }
    for (offset, byte) in [
        (0, 0),
        (59, 3),
        (69, 2),
        (74, 2),
        (75, 1),
        (88, 1),
        (101, 2),
        (109, 0),
        (119, 12),
        (122, 64),
        (130, 0),
        (130, 192),
        (143, 4),
        (143, 1),
        (141, 2),
    ] {
        let mut broken = info.clone();
        broken[offset] = byte;
        assert!(
            select(&list, &broken, 1, "").is_none(),
            "index offset {offset}"
        );
    }
}

fn descriptor_tag(bytes: &mut [u8], kind: u16) {
    bytes[..2].copy_from_slice(&kind.to_le_bytes());
    bytes[2] = 3;
    bytes[4] = 0;
    bytes[4] = bytes[..16].iter().fold(0u8, |sum, b| sum.wrapping_add(*b));
}

fn udf_fixture() -> Vec<[u8; 2048]> {
    let mut blocks = vec![[0u8; 2048]; 266];
    let anchor = &mut blocks[256];
    descriptor_tag(anchor, 2);
    anchor[16..20].copy_from_slice(&(3u32 * 2048).to_le_bytes());
    anchor[20..24].copy_from_slice(&257u32.to_le_bytes());
    let partition = &mut blocks[257];
    descriptor_tag(partition, 5);
    partition[188..192].copy_from_slice(&260u32.to_le_bytes());
    partition[192] = 6;
    let volume = &mut blocks[258];
    descriptor_tag(volume, 6);
    volume[213] = 8;
    volume[249] = 8;
    volume[264] = 6;
    volume[268] = 1;
    volume[440..442].copy_from_slice(&[1, 6]);
    descriptor_tag(&mut blocks[259], 8);
    let set = &mut blocks[260];
    descriptor_tag(set, 256);
    set[401] = 8;
    set[404] = 1;
    for (i, name) in ["BDMV", "STREAM", "00001.M2TS"].iter().enumerate() {
        let dir = &mut blocks[261 + i];
        descriptor_tag(dir, 261);
        dir[27] = 4;
        dir[34] = 3;
        let len = (39 + name.len()).next_multiple_of(4) as u8;
        dir[56] = len;
        dir[172] = len;
        let entry = &mut dir[176..];
        descriptor_tag(entry, 257);
        entry[18] = if i < 2 { 2 } else { 0 };
        entry[19] = 1 + name.len() as u8;
        entry[21] = 8;
        entry[24] = 2 + i as u8;
        entry[38] = 8;
        entry[39..39 + name.len()].copy_from_slice(name.as_bytes());
    }
    let file = &mut blocks[264];
    descriptor_tag(file, 266);
    file[27] = 5;
    file[56] = 192;
    file[212] = 8;
    file[217] = 8;
    file[220] = 5;
    blocks
}

#[test]
fn udf_resolves_embedded_directories_and_rejects_ambiguous_references() {
    let mut blocks = udf_fixture();
    let file = tempfile().unwrap();
    let size = 2048 * blocks.len() as u64;
    file.set_len(size).unwrap();
    let mut image = Image { file, size };
    let read = |image: &mut Image, blocks: &[[u8; 2048]]| {
        image
            .file
            .write_all_at(blocks[256..].as_flattened(), 256 * 2048)
            .unwrap();
        udf::title(image, 1, "")
    };
    let expected = [Extent {
        start: 265 * 2048,
        length: 192,
    }];
    assert_eq!(read(&mut image, &blocks).unwrap().layout.parts, expected);
    for (block, offset, value) in [
        (256, 4, 0),
        (257, 192, 7),
        (258, 213, 4),
        (258, 249, 0),
        (258, 268, 3),
        (261, 27, 5),
        (261, 34, 2),
        (261, 176 + 38, 7),
        (261, 176 + 18, 6),
        (264, 27, 4),
        (264, 34, 2),
        (264, 212, 7),
        (264, 217, 0),
        (264, 220, 6),
        (264, 56, 0),
    ] {
        let old = blocks[block][offset];
        blocks[block][offset] = value;
        assert!(
            read(&mut image, &blocks).is_none(),
            "sector {block} offset {offset}"
        );
        blocks[block][offset] = old;
    }
    for (block, offset) in [(256, 0), (260, 0), (261, 176), (264, 0)] {
        let old = blocks[block];
        descriptor_tag(&mut blocks[block][offset..], 1);
        assert!(read(&mut image, &blocks).is_none());
        blocks[block] = old;
    }
    // Optional index directories may exist on a disc without any playlists.
    let dir = &mut blocks[262];
    for (offset, name) in [(224, "PLAYLIST"), (272, "CLIPINF")] {
        dir.copy_within(176..224, offset);
        dir[offset + 19] = (1 + name.len()) as u8;
        dir[offset + 24] = 1;
        dir[offset + 39..offset + 39 + name.len()].copy_from_slice(name.as_bytes());
    }
    dir[56] = 144;
    dir[172] = 144;
    let stream = &mut blocks[263];
    stream.copy_within(176..228, 228);
    stream[267..277].copy_from_slice(b"README.TXT");
    stream[56] = 104;
    stream[172] = 104;
    assert_eq!(read(&mut image, &blocks).unwrap().layout.parts, expected);
    let root = &mut blocks[261];
    root.copy_within(176..220, 220);
    root[56] = 88;
    root[172] = 88;
    assert!(read(&mut image, &blocks).is_none());
    // Skip the deleted duplicate. The second record uses 16-bit compressed Unicode.
    let root = &mut blocks[261];
    root[176 + 18] = 6;
    root[56] = 92;
    root[172] = 92;
    root[220 + 19] = 9;
    root[220 + 38..220 + 47].copy_from_slice(&[16, 0, b'B', 0, b'D', 0, b'M', 0, b'V']);
    assert_eq!(read(&mut image, &blocks).unwrap().layout.parts, expected);

    blocks[261][259] = 1;
    assert!(read(&mut image, &blocks).is_none());
    blocks[261][259] = 0;
    let volume = &mut blocks[258];
    volume[264] = 70;
    volume[268] = 2;
    assert!(read(&mut image, &blocks).is_none());
    let map = &mut blocks[258][446..];
    map[..2].copy_from_slice(&[2, 64]);
    map[5..28].copy_from_slice(b"*UDF Metadata Partition");
    map[40] = 6;
    map[44] = 5;
    // The primary is outside the partition. The mirror maps the file set.
    let mirror = &mut blocks[265];
    descriptor_tag(mirror, 261);
    mirror[27] = 251;
    mirror[57] = 8;
    mirror[172] = 8;
    mirror[177] = 8;
    blocks[258][256] = 1;
    assert_eq!(read(&mut image, &blocks).unwrap().layout.parts, expected);
}

#[test]
fn iso_requires_complete_named_extents_and_bounded_directories() {
    let file = tempfile().unwrap();
    file.set_len(48 * 2048).unwrap();
    let mut image = Image {
        file,
        size: 48 * 2048,
    };
    for sector in 16..48 {
        image
            .file
            .write_all_at(b"\x00CD001\x01", sector * 2048)
            .unwrap();
    }
    assert!(image.root().is_none());
    let large = Extent {
        start: 0,
        length: (4 << 20) + 1,
    };
    assert!(image.read(large).is_none());
    assert!(Layout::from(large).read(&mut image).is_none());
    let mut inconsistent = Layout::from(Extent {
        start: 0,
        length: 12,
    });
    inconsistent.length += 1;
    assert!(inconsistent.range(0, 13).is_none());
    let record = |name: &[u8], start: u32, flags: u8| {
        let mut row = vec![0u8; (33 + name.len()).next_multiple_of(2)];
        row[0] = row.len() as u8;
        for (offset, value) in [(2, start), (10, 2048)] {
            row[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            row[offset + 4..offset + 8].copy_from_slice(&value.to_be_bytes());
        }
        row[25] = flags;
        row[32] = name.len() as u8;
        row[33..33 + name.len()].copy_from_slice(name);
        row
    };
    let mut entries = |rows: &[Vec<u8>]| {
        let bytes = rows.concat();
        image.file.write_all_at(&bytes, 0).unwrap();
        image.entries(
            &Extent {
                start: 0,
                length: bytes.len() as u64,
            }
            .into(),
            false,
        )
    };
    let first = record(b"00001.M2TS;1", 1, 128);
    assert!(entries(std::slice::from_ref(&first)).is_none());
    assert!(entries(&[first.clone(), record(b"00002.M2TS", 2, 0)]).is_none());
    assert!(entries(&[record(b"00001.M2TS", 1, 0), record(b"00001.m2ts", 2, 0)]).is_none());
    let files = entries(&[record(b"\xff", 4, 0), first, record(b"00001.M2TS", 3, 0)]).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files["00001.M2TS"].length, 4096);
    assert_eq!(files["00001.M2TS"].parts[1].start, 6144);
}
