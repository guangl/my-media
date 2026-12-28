use super::{BLOCK, Disc, Extent, catalogue, directory, pack, parse, record, ticks};
use crate::playback::tests::iso::{clip, fixture, with_first};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Write,
    os::unix::fs::symlink,
};
use tempfile::{TempDir, tempfile};

const PVD: usize = 16 * BLOCK;
const FILES: usize = 21 * BLOCK;
const VMG: usize = 24 * BLOCK;
const TITLE: usize = 25 * BLOCK;
const VTS: usize = 26 * BLOCK;
const PTT: usize = 27 * BLOCK;
const PGCI: usize = 28 * BLOCK;
const PG: usize = PGCI + 16;
const CELL: usize = PG + 238;
const POS: usize = PG + 310;
const ADDR: usize = 29 * BLOCK;
const NAV: usize = 30 * BLOCK;

fn file(data: &[u8]) -> File {
    let mut f = tempfile().unwrap();
    f.write_all(data).unwrap();
    f
}
fn corrupt(raw: &[u8], cases: &[(usize, u8)]) {
    for &(at, value) in cases {
        let mut copy = raw.to_vec();
        copy[at] = value;
        assert!(
            parse(&file(&copy)).is_none(),
            "accepted {value} at byte {at}"
        );
    }
}
fn set_extent(row: &mut [u8], offset: usize, value: u32) {
    row[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    row[offset + 4..offset + 8].copy_from_slice(&value.to_be_bytes());
}
#[test]
fn iso_records_require_consistent_lengths_and_bounds() {
    let raw = fixture();
    let row = &raw[PVD + 156..PVD + 190];
    assert!(record(&row[..32], 42, 1).is_none());
    assert!(record(row, 20, 1).is_none());
    assert!(record(row, 42, 2).is_none());
    for (pos, n) in [
        (0, 33),
        (1, 1),
        (25, 1),
        (26, 1),
        (32, 0),
        (32, 2),
        (33, b'?'),
        (33, 255),
    ] {
        let mut copy = row.to_vec();
        copy[pos] = n;
        assert!(record(&copy, 42, 1).is_none());
    }
    for (pos, n) in [(2, 16), (10, 0), (10, 1)] {
        let mut copy = row.to_vec();
        set_extent(&mut copy, pos, n);
        assert!(record(&copy, 42, 1).is_none());
    }
    let root = Extent {
        start: 20,
        count: 1,
        dir: true,
    };
    let f = file(&raw);
    for wrong in [Extent { dir: false, ..root }, Extent { count: 129, ..root }] {
        assert!(directory(&f, wrong, root, 42, 1).is_none());
    }
    // A sector can end exactly at the last entry, with no zero fill.
    let mut data = raw.clone();
    let mut at = 20 * BLOCK + 68;
    for i in 0..55 {
        data[at..at + 34].copy_from_slice(row);
        data[at] = 36;
        data[at + 32] = 3;
        data[at + 33..at + 36].copy_from_slice(format!("{i:03}").as_bytes());
        at += 36;
    }
    assert_eq!(
        directory(&file(&data), root, root, 42, 1).unwrap().len(),
        55
    );
}
#[test]
fn catalogue_validates_descriptors_directories_and_backups() {
    let mut raw = fixture();
    assert!(catalogue(&file(&[])).is_none());
    assert!(catalogue(&file(&raw[1..])).is_none());
    corrupt(
        &raw,
        &[
            (PVD, 2),
            (PVD + 189, 1),
            (17 * BLOCK, 1),
            (17 * BLOCK + 1, 0),
            (17 * BLOCK + 6, 2),
            (20 * BLOCK + 68 + 25, 0),
            (20 * BLOCK + 68 + 33, b'A'),
            (FILES + 68 + 25, 2),
            (FILES + 68 + 33, b'B'),
            (FILES + 34 + 33, 0),
            (FILES + BLOCK - 1, 1),
        ],
    );
    for (p, v) in [
        (PVD + 80, 41),
        (FILES + 2, 22),
        (FILES + 36, 22),
        (FILES + 70, 25),
    ] {
        let mut copy = raw.clone();
        set_extent(&mut copy, p, v);
        assert!(catalogue(&file(&copy)).is_none());
    }
    for p in [120, 128] {
        let mut copy = raw.clone();
        copy[PVD + p..PVD + p + 4].fill(0);
        assert!(catalogue(&file(&copy)).is_none());
    }
    raw.copy_within(17 * BLOCK..18 * BLOCK, 18 * BLOCK);
    raw[17 * BLOCK] = 2;
    assert!(catalogue(&file(&raw)).is_some());
    corrupt(&raw, &[(17 * BLOCK + 6, 0)]);
    let extra = FILES + 68 + 4 * 48;
    raw.copy_within(FILES + 68..FILES + 116, extra);
    set_extent(&mut raw, extra + 2, 22);
    raw[extra + 33..extra + 47].copy_from_slice(b"VIDEO_TS.BUP;1");
    assert!(parse(&file(&raw)).is_some());
    set_extent(&mut raw, extra + 10, BLOCK as u32);
    assert!(catalogue(&file(&raw)).is_none());
    raw[extra + 42..extra + 45].copy_from_slice(b"VOB");
    raw[VMG + 15] += 1;
    raw[TITLE + 19] += 1;
    assert!(parse(&file(&raw)).is_some());
}
#[test]
fn title_tables_must_describe_one_linear_program() {
    let raw = fixture();
    corrupt(
        &raw,
        &[
            (VMG, 0),
            (VMG + 31, 0),
            (VMG + 15, 4),
            (VTS + 199, 6),
            (VTS + 15, 19),
            (VTS + 515, 0),
            (VTS + 203, 2),
            (VTS + 207, 3),
            (VTS + 227, 4),
            (VMG + 199, 0),
            (TITLE + 7, 6),
            (TITLE + 7, 18),
            (VMG + 63, 2),
            (TITLE + 1, 2),
            (TITLE + 8, 224),
            (TITLE + 9, 2),
            (TITLE + 14, 0),
            (TITLE + 19, 3),
            (TITLE + 11, 0),
            (PTT + 1, 2),
            (PTT + 11, 13),
            (PTT + 7, 18),
            (PTT + 19, 1),
            (PGCI + 6, 0),
            (PGCI + 1, 2),
            (PGCI + 8, 2),
            (PGCI + 9, 1),
            (PGCI + 15, 17),
            (PG + 2, 1),
            (PG + 3, 1),
            (PG + 156, 1),
            (PG + 231, 235),
            (PG + 233, 237),
            (PG + 235, 53),
            (PG + 235, 55),
            (PG + 236, 0),
            (PG + 237, 1),
            (ADDR + 7, 42),
            (NAV + 3, 14),
            (NAV + 15, 9),
            (NAV + 15, 3),
        ],
    );
}
#[test]
fn command_table_must_be_bounded_and_have_no_cell_commands() {
    let mut raw = fixture();
    raw.copy_within(PG + 236..PGCI + 338, PG + 244);
    raw[PGCI + 7] += 8;
    for relative in [231, 233, 235] {
        raw[PG + relative] += 8;
    }
    raw[PG + 229] = 236;
    raw[PG + 236..PG + 244].fill(0);
    raw[PG + 243] = 7;
    assert!(parse(&file(&raw)).is_some());
    corrupt(&raw, &[(PG + 229, 235), (PG + 241, 1), (PG + 243, 6)]);
    raw[PG + 237] = 1;
    raw[PG + 243] = 15;
    assert!(parse(&file(&raw)).is_none());
}
#[test]
fn cell_identity_address_navigation_and_time_must_agree() {
    let mut raw = fixture();
    corrupt(
        &raw,
        &[
            (POS + 1, 0),
            (POS + 3, 0),
            (POS + 2, 1),
            (POS + 3, 2),
            (CELL, 1),
            (CELL + 1, 1),
            (CELL + 15, 1),
            (CELL + 11, 1),
            (CELL + 24 + 23, 1),
            (CELL + 23, 9),
            (ADDR + 15, 1),
            (ADDR + 19, 1),
            (NAV + 7, 1),
            (CELL + 19, 1),
            (CELL + 6, 0),
            (CELL + 7, 0xc0),
            (ADDR + 1, 2),
            (PG + 6, 7),
        ],
    );
    raw[POS + 7] = 1;
    raw[ADDR + 22] = 1;
    assert!(parse(&file(&raw)).is_none());
    raw[POS + 7] = 2;
    raw[ADDR + 22] = 2;
    raw[CELL + 48 + 23] = 7;
    raw[ADDR + 43] = 7;
    assert!(parse(&file(&raw)).is_none());
}
#[test]
fn dvd_times_use_bcd_and_frame_rate_specific_bounds() {
    for (m, s, f, expected) in [
        (0x12, 0x34, 0x41, Some((12 * 60 + 34) * 90000 + 3600)),
        (0, 0, 0xc1, Some(3003)),
        (0x60, 0, 0x40, None),
        (0, 0x60, 0x40, None),
        (0xa0, 0, 0x40, None),
        (0x0a, 0, 0x40, None),
        (0, 0, 0x65, None),
        (0, 0, 0xf0, None),
        (0, 0, 0, None),
    ] {
        assert_eq!(ticks(&[0, 0, 0, 0, 0, m, s, f]), expected);
    }
}
#[test]
fn pack_enforces_mpeg_headers_and_stream_types() {
    let raw = fixture();
    let nav = &raw[32 * BLOCK..33 * BLOCK];
    let video = &raw[33 * BLOCK..34 * BLOCK];
    assert!(pack(&[], false).is_none());
    for pos in [0, 4, 6, 8, 9, 12, 13, 14, 38, 1024] {
        let mut d = nav.to_vec();
        d[pos] = !d[pos];
        assert_eq!(pack(&d, true), None, "nav byte {pos}");
    }
    let mut d = nav.to_vec();
    d[13] += 1;
    d[14] = 255;
    assert!(pack(&d, true).is_none());
    for (at, x) in [
        (14, 1),
        (18, 8),
        (20, 0),
        (21, 0x40),
        (21, 0x80),
        (17, 0xff),
        (13, 0xf9),
    ] {
        let mut d = video.to_vec();
        d[at] = x;
        assert_eq!(pack(&d, false), None, "video byte {at}");
    }
    for len in [0, 3, 4] {
        let mut d = video.to_vec();
        d[18] = 0;
        d[19] = len;
        d[22] = 1;
        assert!(pack(&d, false).is_none());
    }
    for (kind, sub, mask) in [
        (0xbe, 0, Some(0)),
        (0xc0, 0, Some(2)),
        (0xbd, 0x20, Some(0)),
        (0xbd, 0xa0, Some(2)),
        (0xbd, 0xff, None),
    ] {
        let mut d = video.to_vec();
        d[17] = kind;
        d[23] = sub;
        assert_eq!(pack(&d, false), mask);
    }
}
#[test]
fn long_chapter_opening_stops_on_navigation_boundary() {
    let raw = fixture();
    let f = file(&raw);
    let dir = TempDir::new().unwrap();
    let disc = Disc {
        parts: vec![Extent {
            start: 32,
            count: 3,
            dir: false,
        }],
        nav: BTreeSet::from([0, 3]),
        chapters: vec![(0, 81921, 3600.), (0, 2, 1.)],
    };
    let dest = dir.path().join("opening");
    disc.extract(&f, 0, &dest, true).unwrap();
    assert_eq!(fs::read(dest).unwrap(), &raw[32 * BLOCK..35 * BLOCK]);
    assert!(
        disc.extract(&f, 1, &dir.path().join("no-audio"), false)
            .is_none()
    );
}

#[test]
fn oversized_ifo_is_rejected_even_inside_the_volume() {
    let mut raw = fixture();
    let start = (raw.len() / BLOCK) as u32;
    raw.resize((start as usize + 1025) * BLOCK, 0);
    set_extent(&mut raw, PVD + 80, start + 1025);
    set_extent(&mut raw, FILES + 70, start);
    set_extent(&mut raw, FILES + 78, 1025 * BLOCK as u32);
    assert!(catalogue(&file(&raw)).is_none());
}

#[test]
fn ntsc_chapters_accumulate_ticks_before_converting_to_seconds() {
    let mut raw = fixture();
    for i in 0..3 {
        raw[CELL + i * 24 + 7] = 0xc1;
    }
    raw[PG + 7] = 0xc3;
    let disc = parse(&file(&raw)).unwrap();
    assert_eq!(disc.chapters[0].2, 183003.0 / 90000.0);
    assert_eq!(disc.chapters[1].2, 366006.0 / 90000.0);
}

#[test]
fn duplicate_missing_and_additional_title_sets_are_rejected() {
    let mut raw = fixture();
    let pos = FILES + 68 + 3 * 48 + 33;
    for name in [b"VTS_01_1.VOB;1", b"VTS_01_3.VOB;1", b"VTS_02_1.VOB;1"] {
        raw[pos..pos + 14].copy_from_slice(name);
        assert!(parse(&file(&raw)).is_none());
    }
}

#[test]
fn extraction_validates_packs_beyond_the_first_read_batch() {
    let mut raw = with_first(clip(b'X').repeat(190));
    let dir = TempDir::new().unwrap();
    let disc = parse(&file(&raw)).unwrap();
    assert_eq!(disc.chapters[0], (0, 570, 2.0));
    raw[(32 + 550) * BLOCK + 20] |= 0x30;
    for (name, opening) in [("preview", true), ("all", false)] {
        assert!(
            disc.extract(&file(&raw), 0, &dir.path().join(name), opening)
                .is_none()
        );
    }
}

#[test]
fn opening_across_the_gap_ignores_later_packs_but_requires_a_navigation_mark() {
    let mut raw = fixture();
    let mut disc = parse(&file(&raw)).unwrap();
    let dir = TempDir::new().unwrap();
    raw[41 * BLOCK + 20] |= 0x30;
    let source = file(&raw);
    // Extend the chapter beyond the preview limit. The last usable mark
    // remains at sector six, just after the first three-sector cell.
    disc.chapters[1].1 = 81924;
    let preview = dir.path().join("preview");
    disc.extract(&source, 1, &preview, true).unwrap();
    assert_eq!(fs::read(preview).unwrap(), clip(b'B'));
    assert!(
        disc.extract(&source, 1, &dir.path().join("full"), false)
            .is_none()
    );
    disc.nav.remove(&6);
    let missing = dir.path().join("missing");
    assert!(disc.extract(&source, 1, &missing, true).is_none());
    assert!(!missing.exists());
}

#[test]
fn extraction_never_overwrites_files_or_follows_destination_symlinks() {
    let raw = fixture();
    let source = file(&raw);
    let disc = parse(&source).unwrap();
    let dir = TempDir::new().unwrap();
    let dest = dir.path().join("output.mpg");
    let link = dir.path().join("link.mpg");
    fs::write(&dest, b"existing").unwrap();
    symlink(&dest, &link).unwrap();
    for opening in [false, true] {
        assert!(disc.extract(&source, 0, &dest, opening).is_none());
        assert!(disc.extract(&source, 0, &link, opening).is_none());
        assert!(link.is_symlink());
        assert_eq!(fs::read(&dest).unwrap(), b"existing");
        let missing = dir.path().join("missing");
        assert!(disc.extract(&source, 2, &missing, opening).is_none());
        assert!(!missing.exists());
    }
}

#[test]
fn opening_and_full_extraction_require_readable_audio_and_video() {
    let raw = fixture();
    let disc = parse(&file(&raw)).unwrap();
    for opening in [false, true] {
        for sector in [33, 34] {
            let mut damaged = raw.clone();
            damaged[sector * BLOCK + 17] = 0xbe;
            let dir = TempDir::new().unwrap();
            assert!(
                disc.extract(
                    &file(&damaged),
                    0,
                    &dir.path().join("missing-stream"),
                    opening
                )
                .is_none()
            );
            let truncated = file(&raw[..sector * BLOCK]);
            assert!(
                disc.extract(&truncated, 0, &dir.path().join("truncated"), opening)
                    .is_none()
            );
        }
    }
}
