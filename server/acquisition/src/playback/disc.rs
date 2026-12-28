//! Read a single, linear, unencrypted title. No mounts or DVD VM execution.
use crate::model::matches;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Write,
    os::unix::fs::FileExt,
    path::Path,
};

const BLOCK: usize = 2048;
fn check(ok: bool) -> Option<()> {
    ok.then_some(())
}
fn u(d: &[u8], p: usize) -> Option<usize> {
    Some(u32::from_be_bytes(d.get(p..p + 4)?.try_into().ok()?) as usize)
}
fn short(d: &[u8], p: usize) -> Option<usize> {
    Some(u16::from_be_bytes(d.get(p..p + 2)?.try_into().ok()?) as usize)
}
fn both(d: &[u8], p: usize, n: usize) -> Option<usize> {
    let a = d.get(p..p + n)?;
    check(a.iter().rev().eq(d.get(p + n..p + n * 2)?.iter()))?;
    Some(a.iter().rev().fold(0, |v, b| v * 256 + *b as usize))
}
fn read(file: &File, first: usize, count: usize) -> Option<Vec<u8>> {
    check(count <= 1024)?;
    let mut data = vec![0; BLOCK * count];
    file.read_exact_at(&mut data, (first * BLOCK) as u64).ok()?;
    Some(data)
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct Extent {
    start: usize,
    count: usize,
    dir: bool,
}
fn record(d: &[u8], limit: usize, seq: usize) -> Option<(&str, Extent)> {
    check(
        d.len() >= 34
            && usize::from(d[0]) == d.len()
            && d[1] == 0
            && matches!(d[25], 0 | 2)
            && d[26..28] == [0, 0]
            && both(d, 28, 2)? == seq,
    )?;
    let start = both(d, 2, 4)?;
    let size = both(d, 10, 4)?;
    check(start > 16 && size > 0 && size % BLOCK == 0 && start + size / BLOCK <= limit)?;
    let len = usize::from(d[32]);
    check(len > 0 && d.len() == 33 + len + usize::from(len.is_multiple_of(2)))?;
    let name = std::str::from_utf8(d.get(33..33 + len)?).ok()?;
    check(
        matches!(name, "\0" | "\x01")
            || matches(r"^[A-Z0-9_]{1,31}(?:\.[A-Z0-9_]{1,15})?(?:;1)?$", name),
    )?;
    Some((
        name.strip_suffix(";1").unwrap_or(name),
        Extent {
            start,
            count: size / BLOCK,
            dir: d[25] == 2,
        },
    ))
}
fn directory(
    file: &File,
    folder: Extent,
    parent: Extent,
    limit: usize,
    seq: usize,
) -> Option<BTreeMap<String, Extent>> {
    check(folder.dir && folder.count <= 128)?;
    let mut map = BTreeMap::new();
    for block in read(file, folder.start, folder.count)?
        .as_chunks::<BLOCK>()
        .0
    {
        let mut pos = 0;
        while pos < BLOCK && block[pos] != 0 {
            let end = pos + usize::from(block[pos]);
            let (name, e) = record(block.get(pos..end)?, limit, seq)?;
            check(map.insert(name.to_string(), e).is_none())?;
            pos = end;
        }
        check(block[pos..].iter().all(|&v| v == 0))?;
    }
    check(map.remove("\0")? == folder && [parent, folder].contains(&map.remove("\x01")?))?;
    Some(map)
}
fn catalogue(file: &File) -> Option<BTreeMap<String, Extent>> {
    let bytes = usize::try_from(file.metadata().ok()?.len()).ok()?;
    check((20 * BLOCK..=9 << 30).contains(&bytes) && bytes.is_multiple_of(BLOCK))?;
    let limit = bytes / BLOCK;
    let d = read(file, 16, 1)?;
    check(
        &d[..7] == b"\x01CD001\x01"
            && both(&d, 80, 4)? == limit
            && both(&d, 128, 2)? == BLOCK
            && both(&d, 120, 2)? == 1,
    )?;
    let seq = both(&d, 124, 2)?;
    let (name, root) = record(&d[156..190], limit, seq)?;
    check(name == "\0" && seq <= 1)?;
    let mut offset = 17;
    loop {
        check(offset < root.start.min(32))?;
        let d = read(file, offset, 1)?;
        check(&d[1..6] == b"CD001")?;
        offset += 1;
        if d[0] == 255 {
            check(d[6] <= 1)?;
            break;
        }
        check(d[0] == 2 && d[6] == 1)?
    }
    let entries = directory(file, root, root, limit, seq)?;
    check(
        entries
            .iter()
            .all(|(k, e)| e.dir && matches!(k.as_str(), "VIDEO_TS" | "AUDIO_TS")),
    )?;
    let files = directory(file, *entries.get("VIDEO_TS")?, root, limit, seq)?;
    check(files.iter().all(|(k, e)| {
        !e.dir
            && matches(
                r"^(?:(?:VIDEO_TS|VTS_01_0)\.(?:IFO|BUP|VOB)|VTS_01_[1-9]\.VOB)$",
                k,
            )
    }))?;
    let mut extents = entries
        .values()
        .chain(files.values())
        .chain([&root])
        .collect::<Vec<_>>();
    extents.sort_by_key(|x| x.start);
    for e in extents {
        check(e.start >= offset)?;
        offset = e.start + e.count
    }
    for name in ["VIDEO_TS", "VTS_01_0"] {
        let len = files.get(&format!("{name}.IFO"))?.count;
        check(
            len <= 1024
                && files
                    .get(&format!("{name}.BUP"))
                    .is_none_or(|b| b.count == len),
        )?;
    }
    Some(files)
}
fn table(d: &[u8], ptr: usize) -> Option<&[u8]> {
    let start = u(d, ptr)? * BLOCK;
    let len = u(d, start + if ptr == 228 { 0 } else { 4 })? + 1;
    check(start >= BLOCK && len >= 8)?;
    d.get(start..start + len)
}
fn ticks(d: &[u8]) -> Option<usize> {
    let decimal = |x: u8| (x / 16 < 10 && x % 16 < 10).then_some(usize::from(x / 16 * 10 + x % 16));
    let (h, m, s, f) = (
        decimal(d[4])?,
        decimal(d[5])?,
        decimal(d[6])?,
        decimal(d[7] & 63)?,
    );
    let step = match d[7] >> 6 {
        1 if f < 25 => 3600,
        3 if f < 30 => 3003,
        _ => return None,
    };
    check(m < 60 && s < 60)?;
    Some(((h * 60 + m) * 60 + s) * 90000 + f * step)
}
pub(super) struct Disc {
    parts: Vec<Extent>,
    nav: BTreeSet<usize>,
    pub chapters: Vec<(usize, usize, f64)>,
}
pub(super) fn parse(file: &File) -> Option<Disc> {
    let map = catalogue(file)?;
    let mut parts = vec![];
    for i in 1..=9 {
        if let Some(p) = map.get(&format!("VTS_01_{i}.VOB")) {
            check(parts.len() + 1 == i)?;
            parts.push(*p)
        }
    }
    let sectors = parts.iter().map(|p| p.count).sum::<usize>();
    let header = |name: &str, sig: &[u8]| {
        let e = map.get(name)?;
        let d = read(file, e.start, e.count)?;
        check(d.starts_with(sig) && u(&d, 28)? + 1 == e.count)?;
        Some(d)
    };
    let vmg = header("VIDEO_TS.IFO", b"DVDVIDEO-VMG")?;
    let v = header("VTS_01_0.IFO", b"DVDVIDEO-VTS")?;
    let blocks = |name: &str| map.get(name).map_or(0, |e| e.count);
    check(
        u(&vmg, 12)? + 1 == vmg.len() / BLOCK * 2 + blocks("VIDEO_TS.VOB")
            && u(&v, 196)? == v.len() / BLOCK + blocks("VTS_01_0.VOB")
            && u(&v, 12)? + 1 == u(&v, 196)? + sectors + v.len() / BLOCK,
    )?;
    check(
        (1..=8).contains(&short(&v, 514)?)
            && u(&v, 200)? < u(&v, 204)?
            && u(&v, 204)? < u(&v, 224)?
            && u(&v, 224)? < u(&v, 228)?,
    )?;
    let titles = table(&vmg, 196)?;
    check(
        titles.len() == 20
            && short(&vmg, 62)? == 1
            && short(titles, 0)? == 1
            && titles[8] & 0xe0 == 0
            && titles[9] == 1
            && titles[14..16] == [1, 1]
            && u(titles, 16)? == u(&vmg, 12)? + 1,
    )?;
    let count = short(titles, 10)?;
    let ptt = table(&v, 200)?;
    check(
        (1..=99).contains(&count)
            && short(ptt, 0)? == 1
            && u(ptt, 8)? == 12
            && ptt.len() == 12 + 4 * count,
    )?;
    for i in 0..count {
        check(u(ptt, 12 + 4 * i)? == 65537 + i)?
    }
    let pgci = table(&v, 204)?;
    check(
        pgci.len() >= 252
            && short(pgci, 0)? == 1
            && matches!(pgci[8], 1 | 129)
            && pgci[9] == 0
            && u(pgci, 12)? == 16,
    )?;
    let pg = &pgci[16..];
    let n = usize::from(pg[3]);
    check(usize::from(pg[2]) == count && count <= n && pg[156..164] == [0; 8])?;
    let (cmd, programs, cells, pos) = (
        short(pg, 228)?,
        short(pg, 230)?,
        short(pg, 232)?,
        short(pg, 234)?,
    );
    check(
        236 <= programs
            && programs + count <= cells
            && cells + n * 24 <= pos
            && pos + n * 4 <= pg.len(),
    )?;
    if cmd != 0 {
        let len = 8 * (1 + short(pg, cmd)? + short(pg, cmd + 2)?);
        check(
            cmd >= 236
                && short(pg, cmd + 4)? == 0
                && len == short(pg, cmd + 6)? + 1
                && cmd + len <= programs,
        )?
    }
    let mut starts = pg[programs..programs + count]
        .iter()
        .map(|&x| usize::from(x))
        .collect::<Vec<_>>();
    starts.push(n + 1);
    check(starts[0] == 1 && starts.windows(2).all(|p| p[0] < p[1]))?;
    let addr = table(&v, 224)?;
    let marks = table(&v, 228)?;
    check(addr.len() == 8 + 12 * n && marks.len() % 4 == 0 && marks.len() <= 1 << 20)?;
    let mut nav = BTreeSet::new();
    for p in (4..marks.len()).step_by(4) {
        let m = u(marks, p)?;
        check(m < sectors && nav.last().is_none_or(|last| m > *last))?;
        nav.insert(m);
    }
    let mut identifiers = BTreeSet::new();
    let mut boundaries = vec![(0, 0)];
    let mut elapsed = 0;
    let mut offset = 0;
    for i in 0..n {
        let p = pos + 4 * i;
        let key = (short(pg, p)?, pg[p + 3]);
        let a = 8 + 12 * i;
        check(
            key.0 > 0
                && key.1 > 0
                && pg[p + 2] == 0
                && key == (short(addr, a)?, addr[a + 2])
                && identifiers.insert(key),
        )?;
        let c = &pg[cells + i * 24..cells + (i + 1) * 24];
        let end = u(c, 20)?;
        check(
            c[0] & !0x0a == 0
                && c[1..4] == [0; 3]
                && u(c, 12)? == 0
                && u(c, 8)? == offset
                && end >= offset
                && end < sectors,
        )?;
        check(
            u(addr, a + 4)? == offset
                && u(addr, a + 8)? == end
                && nav.contains(&offset)
                && nav.range(..=end).next_back() == Some(&u(c, 16)?),
        )?;
        let duration = ticks(c)?;
        check(duration > 0 && c[7] >> 6 == pg[7] >> 6)?;
        elapsed += duration;
        offset = end + 1;
        boundaries.push((offset, elapsed))
    }
    check(
        short(addr, 0)?
            == identifiers
                .iter()
                .map(|k| k.0)
                .collect::<BTreeSet<_>>()
                .len()
            && offset == sectors
            && elapsed.abs_diff(ticks(pg)?) <= 3600,
    )?;
    let chapters = starts
        .windows(2)
        .map(|p| {
            let (a, t) = boundaries[p[0] - 1];
            let (b, u) = boundaries[p[1] - 1];
            (a, b, (u - t) as f64 / 90000.)
        })
        .collect();
    Some(Disc {
        parts,
        nav,
        chapters,
    })
}
fn pack(d: &[u8], nav: bool) -> Option<u8> {
    check(
        d.len() == BLOCK
            && d.starts_with(b"\0\0\x01\xba")
            && d[4] & 0xc4 == 0x44
            && d[6] & 4 != 0
            && d[8] & 4 != 0
            && d[9] & 1 != 0
            && d[12] & 3 == 3
            && d[13] & 0xf8 == 0xf8,
    )?;
    let mut p = 14 + usize::from(d[13] & 7);
    check(d[14..p].iter().all(|&b| b == 255))?;
    if nav {
        check(
            p == 14
                && &d[14..20] == b"\0\0\x01\xbb\0\x12"
                && &d[38..45] == b"\0\0\x01\xbf\x03\xd4\0"
                && &d[1024..1031] == b"\0\0\x01\xbf\x03\xfa\x01",
        )?;
        return Some(0);
    }
    let mut streams = 0;
    while p < BLOCK {
        let len = short(d, p + 4)?;
        let end = p + 6 + len;
        check(len > 0 && end <= BLOCK && d[p..p + 3] == [0, 0, 1])?;
        let stream = d[p + 3];
        if stream != 0xbe {
            check(len > 3 && d[p + 6] & 0xf0 == 0x80)?;
            let flags = usize::from(d[p + 7] >> 6);
            let h = usize::from(d[p + 8]);
            check(flags != 1 && h >= [0, 0, 5, 10][flags] && p + 9 + h < end)?;
            streams |= match stream {
                0xe0 => 1,
                0xc0..=0xc7 => 2,
                0xbd => match d[p + 9 + h] {
                    0x20..=0x3f => 0,
                    0x80..=0x97 | 0xa0..=0xa7 => 2,
                    _ => return None,
                },
                _ => return None,
            }
        }
        p = end;
    }
    Some(streams)
}
impl Disc {
    pub fn extract(&self, file: &File, i: usize, dest: &Path, opening: bool) -> Option<()> {
        let (first, mut end, _) = *self.chapters.get(i)?;
        if opening && end - first > 81920 {
            end = *self.nav.range(first + 1..=first + 81920).next_back()?;
        }
        let mut out = File::create_new(dest).ok()?;
        let mut base = 0;
        let mut streams = 0;
        for part in &self.parts {
            let mut p = first.max(base);
            let stop = end.min(base + part.count);
            while p < stop {
                let n = (stop - p).min(512);
                let data = read(file, part.start + p - base, n)?;
                for (i, d) in data.as_chunks::<BLOCK>().0.iter().enumerate() {
                    streams |= pack(d, self.nav.contains(&(p + i)))?
                }
                out.write_all(&data).ok()?;
                p += n
            }
            base += part.count;
        }
        check(streams == 3 && out.metadata().ok()?.len() == ((end - first) * BLOCK) as u64)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/playback/disc/tests.rs"]
mod tests;
