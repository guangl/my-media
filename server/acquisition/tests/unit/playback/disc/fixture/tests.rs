//! A small ISO 9660 image with one linear DVD-Video title and two chapters.
//! Chapter two crosses the gap between two non-contiguous VOB extents.

const BLOCK: usize = 2048;
const VMG: usize = 24 * BLOCK;
const TITLE: usize = 25 * BLOCK;
const VTS: usize = 26 * BLOCK;
const PTT: usize = 27 * BLOCK;
const PGCI: usize = 28 * BLOCK;
const PG: usize = PGCI + 16;
const ADDR: usize = 29 * BLOCK;
const NAV: usize = 30 * BLOCK;
const BODY: usize = 32;

fn put(data: &mut [u8], pos: usize, value: usize) {
    data[pos..pos + 4].copy_from_slice(&u32::try_from(value).unwrap().to_be_bytes());
}
fn short(data: &mut [u8], pos: usize, value: u16) {
    data[pos..pos + 2].copy_from_slice(&value.to_be_bytes());
}
fn both(data: &mut [u8], pos: usize, value: usize) {
    data[pos..pos + 4].copy_from_slice(&u32::try_from(value).unwrap().to_le_bytes());
    put(data, pos + 4, value);
}
fn both_short(data: &mut [u8], pos: usize, value: u16) {
    data[pos..pos + 2].copy_from_slice(&value.to_le_bytes());
    short(data, pos + 2, value);
}
fn entry(row: &mut [u8], name: &[u8], sector: usize, blocks: usize, dir: bool) {
    row[0] = (33 + name.len()).next_multiple_of(2) as u8;
    both(row, 2, sector);
    both(row, 10, blocks * BLOCK);
    row[25] = if dir { 2 } else { 0 };
    both_short(row, 28, 1);
    row[32] = name.len() as u8;
    row[33..33 + name.len()].copy_from_slice(name);
}
fn catalogue(image: &mut [u8], split: usize) {
    let blocks = image.len() / BLOCK;
    let primary = &mut image[16 * BLOCK..17 * BLOCK];
    primary[..7].copy_from_slice(b"\x01CD001\x01");
    both(primary, 80, blocks);
    both_short(primary, 120, 1);
    both_short(primary, 124, 1);
    both_short(primary, 128, BLOCK as u16);
    entry(&mut primary[156..], b"\0", 20, 1, true);
    image[17 * BLOCK..17 * BLOCK + 7].copy_from_slice(b"\xffCD001\x01");
    for sector in [20, 21] {
        let folder = &mut image[sector * BLOCK..];
        entry(folder, b"\0", sector, 1, true);
        entry(&mut folder[34..], b"\x01", 20, 1, true);
    }
    entry(&mut image[20 * BLOCK + 68..], b"VIDEO_TS", 21, 1, true);
    let second = BODY + split + 1;
    for (i, (name, sector, count)) in [
        (b"VIDEO_TS.IFO;1", 24, 2),
        (b"VTS_01_0.IFO;1", 26, 5),
        (b"VTS_01_1.VOB;1", BODY, split),
        (b"VTS_01_2.VOB;1", second, blocks - second),
    ]
    .into_iter()
    .enumerate()
    {
        entry(
            &mut image[21 * BLOCK + 68 + 48 * i..],
            name,
            sector,
            count,
            false,
        );
    }
}
fn title_tables(image: &mut [u8], sectors: usize) {
    image[VMG..VMG + 12].copy_from_slice(b"DVDVIDEO-VMG");
    put(image, VMG + 12, 3);
    put(image, VMG + 28, 1);
    short(image, VMG + 62, 1);
    put(image, VMG + 196, 1);
    image[TITLE + 9] = 1;
    short(image, TITLE + 10, 2);
    image[TITLE + 14..TITLE + 16].copy_from_slice(&[1, 1]);
    put(image, TITLE + 16, 4);

    image[VTS..VTS + 12].copy_from_slice(b"DVDVIDEO-VTS");
    put(image, VTS + 12, sectors + 9);
    put(image, VTS + 28, 4);
    short(image, VTS + 514, 1);
    for (p, n) in [(196, 5), (200, 1), (204, 2), (224, 3), (228, 4)] {
        put(image, VTS + p, n);
    }
    for (p, len) in [(TITLE, 20), (PTT, 20), (PGCI, 338), (ADDR, 44)] {
        short(image, p, 1);
        put(image, p + 4, len - 1);
    }
    put(image, PTT + 8, 12);
    put(image, PTT + 12, 0x10001);
    put(image, PTT + 16, 0x10002);
    image[PGCI + 8] = 0x81;
    put(image, PGCI + 12, 16);
    image[PG + 2..PG + 8].copy_from_slice(&[2, 3, 0, 0, 6, 0x40]);
    for (p, n) in [(230, 236), (232, 238), (234, 310)] {
        short(image, PG + p, n);
    }
    image[PG + 236..PG + 238].copy_from_slice(&[1, 2]);
}
pub(in crate::playback) fn clip(color: u8) -> Vec<u8> {
    let mut bytes = vec![0; 3 * BLOCK];
    for pack in bytes.as_chunks_mut::<BLOCK>().0 {
        pack[..14].copy_from_slice(b"\0\0\x01\xba\x44\0\x04\0\x04\x01\x01\x89\xc3\xf8");
    }
    bytes[14..20].copy_from_slice(b"\0\0\x01\xbb\0\x12");
    bytes[38..45].copy_from_slice(b"\0\0\x01\xbf\x03\xd4\0");
    bytes[1024..1031].copy_from_slice(b"\0\0\x01\xbf\x03\xfa\x01");
    for (block, stream) in [(1, 0xe0), (2, 0xbd)] {
        let pack = &mut bytes[block * BLOCK..(block + 1) * BLOCK];
        pack[14..24].copy_from_slice(&[0, 0, 1, stream, 7, 0xec, 0x80, 0, 0, 0x80]);
        pack[24..].fill(color);
    }
    bytes
}
pub(in crate::playback) fn with_first(first: Vec<u8>) -> Vec<u8> {
    assert!(first.len().is_multiple_of(BLOCK));
    let split = first.len() / BLOCK + 2;
    let cells = [first, clip(b'B'), clip(b'C')];
    let sectors = cells.iter().map(|c| c.len() / BLOCK).sum::<usize>();
    let mut image = vec![0; (BODY + sectors + 1) * BLOCK];
    catalogue(&mut image, split);
    title_tables(&mut image, sectors);

    let mut marks = 0;
    let mut start = 0;
    for (i, cell) in cells.iter().enumerate() {
        let mut last_nav = None;
        for (j, pack) in cell.as_chunks::<BLOCK>().0.iter().enumerate() {
            let sector = start + j;
            if pack[17] == 0xbb {
                marks += 1;
                put(&mut image, NAV + 4 * marks, sector);
                last_nav = Some(sector);
            }
            let offset = (BODY + sector + usize::from(sector >= split)) * BLOCK;
            image[offset..offset + BLOCK].copy_from_slice(pack);
        }
        let end = start + cell.len() / BLOCK;
        let offset = PG + 238 + i * 24;
        image[offset + 4..offset + 8].copy_from_slice(&[0, 0, 2, 0x40]);
        put(&mut image, offset + 8, start);
        put(&mut image, offset + 16, last_nav.unwrap());
        put(&mut image, offset + 20, end - 1);
        put(&mut image, PG + 310 + i * 4, 0x10001 + i);
        put(&mut image, ADDR + 8 + i * 12, 0x10100 + 256 * i);
        put(&mut image, ADDR + 12 + i * 12, start);
        put(&mut image, ADDR + 16 + i * 12, end - 1);
        start = end;
    }
    put(&mut image, NAV, 4 * marks + 3);
    image[(BODY + split) * BLOCK..(BODY + split + 1) * BLOCK].fill(b'!');
    image
}
pub(in crate::playback) fn fixture() -> Vec<u8> {
    with_first(clip(b'A'))
}
