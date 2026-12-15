//! Read-only ECMA-167 subset. Follow only known video paths in one physical
//! partition. Reject holes and fragmented files before exposing a byte range.
use super::{BLOCK, Extent, Image, bluray_number, bluray_title, dvd_number, dvd_title};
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

fn reference(bytes: &[u8], offset: usize) -> Option<u64> {
    if word(bytes, offset + 8)? != 0 || number(bytes, offset)? != BLOCK {
        return None;
    }
    number(bytes, offset + 4)
}

pub(super) fn title(image: &mut Image) -> Option<Extent> {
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
        || number(&volume, 264)? != 6
        || number(&volume, 268)? != 1
        || volume[440..442] != [1, 6]
        || word(&volume, 444)? != word(&partition, 22)?
    {
        return None;
    }
    let mut disc = Disc {
        image,
        start,
        blocks,
    };
    let set = disc.read(reference(&volume, 248)?)?;
    if descriptor(&set)? != 256 {
        return None;
    }
    let root = disc.entries(reference(&set, 400)?, true)?;
    if let Some(bdmv) = root.get("BDMV") {
        let stream = disc.entries(*bdmv, true)?.remove("STREAM")?;
        return bluray_title(disc.videos(stream)?);
    }
    dvd_title(disc.videos(*root.get("VIDEO_TS")?)?)
}

struct Disc<'a> {
    image: &'a mut Image,
    start: u64,
    blocks: u64,
}

impl Disc<'_> {
    fn read(&mut self, index: u64) -> Option<Vec<u8>> {
        if index >= self.blocks {
            return None;
        }
        block(self.image, self.start + index)
    }

    fn file(&mut self, index: u64, kind: u8) -> Option<Extent> {
        let bytes = self.read(index)?;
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
            3 if kind == 4 && size == len as u64 => {
                return Some(Extent {
                    start: (self.start + index) * BLOCK + offset as u64,
                    length: size,
                });
            }
            _ => return None,
        };
        let mut result: Option<Extent> = None;
        for ad in ads.chunks(width) {
            let length = number(ad, 0)?;
            let location = number(ad, 4)?;
            if ad.len() != width
                || (width == 16 && word(ad, 8)? != 0)
                || !(1..1 << 30).contains(&length)
                || location * BLOCK + length > self.blocks * BLOCK
            {
                return None;
            }
            let next = Extent {
                start: (self.start + location) * BLOCK,
                length,
            };
            if let Some(prev) = &mut result {
                prev.append(next)?;
            } else {
                result = Some(next);
            }
        }
        let mut extent = result?;
        if size == 0 || size > extent.length || extent.length - size >= BLOCK {
            return None;
        }
        extent.length = size;
        Some(extent)
    }

    fn entries(&mut self, index: u64, folders: bool) -> Option<BTreeMap<String, u64>> {
        let dir = self.file(index, 4)?;
        let data = self.image.read(dir)?;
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
                matches!(name.as_str(), "BDMV" | "STREAM" | "VIDEO_TS")
            } else {
                bluray_number(&name).is_some() || dvd_number(&name).is_some()
            };
            if wanted
                && (files.len() >= 4096 || files.insert(name, reference(entry, 20)?).is_some())
            {
                return None;
            }
        }
        Some(files)
    }

    fn videos(&mut self, index: u64) -> Option<BTreeMap<String, Extent>> {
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
