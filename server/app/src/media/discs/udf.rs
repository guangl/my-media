//! Read-only ECMA-167 subset. Follow only known video paths in one physical
//! partition plus an optional UDF 2.50 metadata map.
use super::{BLOCK, Extent, Image, Layout, Title, dvd_title, playlist};
use media_organizer_core::identify::{bluray_number, dvd_number};
use std::collections::BTreeMap;

fn word(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn number(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u32::from_le_bytes(bytes.get(offset..offset + 4)?.try_into().ok()?).into())
}

fn descriptor(bytes: &[u8]) -> Option<u16> {
    let tag = bytes.get(..16)?;
    let sum = tag
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 4)
        .fold(0u8, |sum, (_, byte)| sum.wrapping_add(*byte));
    if sum != tag[4] || !matches!(word(tag, 2)?, 2 | 3) {
        return None;
    }
    let mut crc = 0u16;
    for byte in bytes.get(16..16 + usize::from(word(tag, 10)?))? {
        crc ^= u16::from(*byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 == 0 {
                crc << 1
            } else {
                (crc << 1) ^ 0x1021
            };
        }
    }
    (crc == word(tag, 8)?).then_some(word(tag, 0)?)
}

fn block(image: &mut Image, index: u64) -> Option<Vec<u8>> {
    image.read(Extent {
        start: index * BLOCK,
        length: BLOCK,
    })
}

#[derive(Clone, Copy)]
struct Address {
    partition: u16,
    block: u64,
}

fn reference(bytes: &[u8], offset: usize) -> Option<Address> {
    let length = number(bytes, offset)?;
    if !(BLOCK..1 << 30).contains(&length) || !length.is_multiple_of(BLOCK) {
        return None;
    }
    Some(Address {
        partition: word(bytes, offset + 8)?,
        block: number(bytes, offset + 4)?,
    })
}

pub(super) fn title(image: &mut Image, angle: u32, choice: &str) -> Option<Title> {
    let anchor = block(image, 256)?;
    if descriptor(&anchor)? != 2 {
        return None;
    }
    let first = number(&anchor, 20)?;
    let count = (number(&anchor, 16)? / BLOCK).min(64);
    let mut partition = None;
    let mut volume = None;
    for i in first..first + count {
        let bytes = block(image, i)?;
        match descriptor(&bytes)? {
            5 => partition = Some(bytes),
            6 => volume = Some(bytes),
            8 => break,
            _ => continue,
        }
    }
    let partition = partition?;
    let volume = volume?;
    let start = number(&partition, 188)?;
    let blocks = number(&partition, 192)?;
    if (start + blocks) * BLOCK > image.size
        || number(&volume, 212)? != BLOCK
        || volume[440..442] != [1, 6]
        || word(&volume, 444)? != word(&partition, 22)?
    {
        return None;
    }
    let physical = Layout::from(Extent {
        start: start * BLOCK,
        length: blocks * BLOCK,
    });
    let mut disc = Disc {
        image,
        partitions: vec![physical],
    };
    match (number(&volume, 264)?, number(&volume, 268)?) {
        (6, 1) => {}
        (70, 2) => {
            let map = &volume[446..510];
            if map[..2] != [2, 64]
                || &map[5..28] != b"*UDF Metadata Partition"
                || word(map, 38)? != word(&partition, 22)?
            {
                return None;
            }
            // Metadata file and optional mirror live on the physical partition.
            let primary = Address {
                partition: 0,
                block: number(map, 40)?,
            };
            let mirror = Address {
                partition: 0,
                block: number(map, 44)?,
            };
            let metadata = disc.file(primary, 250).or_else(|| disc.file(mirror, 251))?;
            disc.partitions.push(metadata);
        }
        _ => return None,
    }
    let set = disc
        .location(reference(&volume, 248)?, BLOCK)?
        .read(disc.image)?;
    if descriptor(&set)? != 256 {
        return None;
    }
    let root = disc.entries(reference(&set, 400)?, true)?;
    if let Some(bdmv) = root.get("BDMV") {
        let dirs = disc.entries(*bdmv, true)?;
        let files = disc.files(*dirs.get("STREAM")?)?;
        let lists = match dirs.get("PLAYLIST") {
            Some(dir) => disc.files(*dir)?,
            None => BTreeMap::new(),
        };
        let info = match dirs.get("CLIPINF") {
            Some(dir) => disc.files(*dir)?,
            None => BTreeMap::new(),
        };
        let mut title = playlist::select(disc.image, files, lists, info, angle, choice)?;
        title.layout.bluray(
            root.contains_key("AACS") || root.contains_key("AACS2"),
            angle,
        )?;
        return Some(title);
    }
    let files = disc.files(*root.get("VIDEO_TS")?)?;
    dvd_title(disc.image, files, angle, choice)
}

struct Disc<'a> {
    image: &'a mut Image,
    partitions: Vec<Layout>,
}

impl Disc<'_> {
    fn location(&self, id: Address, size: u64) -> Option<Layout> {
        self.partitions
            .get(usize::from(id.partition))?
            .range(id.block * BLOCK, size)
    }
    fn file(&mut self, index: Address, kind: u8) -> Option<Layout> {
        let entry = self.location(index, BLOCK)?;
        let bytes = entry.read(self.image)?;
        let base = match descriptor(&bytes)? {
            261 => 176, // File Entry
            266 => 216, // Extended File Entry
            _ => return None,
        };
        if bytes[27] != kind {
            return None;
        }
        let size = u64::from_le_bytes(bytes[56..64].try_into().ok()?);
        let offset = base + usize::try_from(number(&bytes, base - 8)?).ok()?;
        let len = usize::try_from(number(&bytes, base - 4)?).ok()?;
        let ads = bytes.get(offset..offset.checked_add(len)?)?;
        let width = match word(&bytes, 34)? & 7 {
            0 => 8,
            1 => 16,
            3 if matches!(kind, 4 | 5) && size == len as u64 => {
                return entry.range(offset as u64, size);
            }
            _ => return None,
        };
        let mut result = Layout::default();
        for ad in ads.chunks(width) {
            let length = number(ad, 0)?;
            if ad.len() != width || !(1..1 << 30).contains(&length) {
                return None;
            }
            let location = Address {
                partition: if width == 16 {
                    word(ad, 8)?
                } else {
                    index.partition
                },
                block: number(ad, 4)?,
            };
            result.append(&self.location(location, length)?)?;
        }
        if size == 0 || size > result.length || result.length - size >= BLOCK {
            return None;
        }
        result.range(0, size)
    }

    fn entries(&mut self, index: Address, folders: bool) -> Option<BTreeMap<String, Address>> {
        let dir = self.file(index, 4)?;
        let data = dir.read(self.image)?;
        let mut rest = data.as_slice();
        let mut files = BTreeMap::new();
        while !rest.is_empty() {
            let start = 38 + usize::from(word(rest, 36)?);
            let end = start + usize::from(rest[19]);
            let length = end.next_multiple_of(4);
            let entry = rest.get(..length)?;
            rest = &rest[length..];
            if descriptor(entry)? != 257 {
                return None;
            }
            // Ignore deleted records and links to the parent.
            if entry[18] & 12 != 0 || (entry[18] & 2 != 0) != folders {
                continue;
            }
            let Some(name) = filename(&entry[start..end]) else {
                continue;
            };
            let wanted = if folders {
                matches!(
                    name.as_str(),
                    "AACS" | "AACS2" | "BDMV" | "STREAM" | "VIDEO_TS" | "PLAYLIST" | "CLIPINF"
                )
            } else {
                bluray_number(&name).is_some()
                    || dvd_number(&name).is_some()
                    || name.ends_with(".IFO")
                    || name.ends_with(".MPLS")
                    || name.ends_with(".CLPI")
            };
            if wanted
                && (files.len() >= 4096 || files.insert(name, reference(entry, 20)?).is_some())
            {
                return None;
            }
        }
        Some(files)
    }

    fn files(&mut self, index: Address) -> Option<BTreeMap<String, Layout>> {
        self.entries(index, false)?
            .into_iter()
            .map(|(name, id)| Some((name, self.file(id, 5)?)))
            .collect()
    }
}

// OSTA compressed Unicode. Only ASCII disc layout names are relevant.
fn filename(bytes: &[u8]) -> Option<String> {
    let (compression, data) = bytes.split_first()?;
    let name = match compression {
        8 => data.to_vec(),
        16 if data.len().is_multiple_of(2) => data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| (pair[0] == 0).then_some(pair[1]))
            .collect::<Option<_>>()?,
        _ => return None,
    };
    Some(String::from_utf8(name).ok()?.to_ascii_uppercase())
}
