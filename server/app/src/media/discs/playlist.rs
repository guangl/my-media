//! Select the longest playable Blu-ray playlist. Map PlayItem timestamps
//! through the selected angle’s own CLPI before constructing byte ranges.
use super::{Image, Layout, Title};
use media_organizer_core::identify::bluray_number;
use std::collections::BTreeMap;

fn integer(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        data.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn count(data: &[u8], offset: usize) -> Option<usize> {
    Some(usize::from(u16::from_be_bytes(
        data.get(offset..offset + 2)?.try_into().ok()?,
    )))
}

struct Playlist<'a> {
    duration: u64,
    angles: u32,
    clips: Vec<Vec<Clip<'a>>>,
}

struct Clip<'a> {
    layout: &'a Layout,
    name: String,
    stc: u8,
    start: u32,
    end: u32,
}

fn clip<'a>(
    item: &[u8],
    files: &'a BTreeMap<String, Layout>,
    start: u32,
    end: u32,
) -> Option<Clip<'a>> {
    if item.get(5..9)? != b"M2TS" || !item[..5].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let id = std::str::from_utf8(&item[..5]).ok()?;
    Some(Clip {
        layout: files.get(&format!("{id}.M2TS"))?,
        name: format!("{id}.CLPI"),
        stc: *item.get(9)?,
        start,
        end,
    })
}

fn parse<'a>(data: &[u8], files: &'a BTreeMap<String, Layout>) -> Option<Playlist<'a>> {
    if !matches!(data.get(..8)?, b"MPLS0100" | b"MPLS0200" | b"MPLS0300") {
        return None;
    }
    let offset = integer(data, 8)? as usize;
    let section = data
        .get(offset + 4..)?
        .get(..integer(data, offset)? as usize)?;
    let items = count(section, 2)?;
    if items == 0 || items > section.len().saturating_sub(6) / 34 {
        return None;
    }
    let mut rest = section.get(6..)?;
    let mut duration = 0;
    let mut clips = Vec::new();
    let mut angles = None;
    for _ in 0..items {
        let len = count(rest, 0)?;
        let item = rest.get(2..2 + len)?;
        rest = &rest[2 + len..];
        if len < 32 {
            return None;
        }
        let start_tick = integer(item, 12)?;
        let end_tick = integer(item, 16)?;
        let ticks = end_tick.checked_sub(start_tick)?;
        if ticks == 0 {
            return None;
        }
        duration += u64::from(ticks);
        let mut choices = vec![clip(item, files, start_tick, end_tick)?];
        if item[10] & 16 != 0 {
            let n = *item.get(32)?;
            if !(2..=9).contains(&n) {
                return None;
            }
            for i in 0..usize::from(n - 1) {
                let start = 34 + 10 * i;
                choices.push(clip(
                    item.get(start..start + 10)?,
                    files,
                    start_tick,
                    end_tick,
                )?);
            }
            angles = Some(angles.unwrap_or(9u32).min(u32::from(n)));
        }
        clips.push(choices);
    }
    Some(Playlist {
        duration,
        angles: angles.unwrap_or(1),
        clips,
    })
}

pub(super) fn select(
    image: &mut Image,
    files: BTreeMap<String, Layout>,
    lists: BTreeMap<String, Layout>,
    info: BTreeMap<String, Layout>,
    angle: u32,
    choice: &str,
) -> Option<Title> {
    let has_lists = lists.keys().any(|name| name.ends_with(".MPLS"));
    let mut best: Option<Playlist<'_>> = None;
    let mut alternatives = Vec::new();
    let mut main = String::new();
    let mut longest = 0;
    let mut selected = None;
    let mut budget = 8 << 20;
    for (name, list) in lists
        .into_iter()
        .filter(|(name, _)| name.ends_with(".MPLS"))
        .take(1024)
    {
        if name.len() != 10
            || !name.as_bytes()[..5].iter().all(u8::is_ascii_digit)
            || list.length > budget
        {
            continue;
        }
        budget -= list.length;
        if let Some(candidate) = list.read(image).and_then(|data| parse(&data, &files)) {
            alternatives.push(name.clone());
            if main.is_empty() || candidate.duration > longest {
                longest = candidate.duration;
                main.clone_from(&name);
                if choice.is_empty() {
                    best = Some(candidate);
                    continue;
                }
            }
            if name == choice {
                selected = Some(candidate)
            }
        }
    }
    if !choice.is_empty() && choice == main {
        return None;
    }
    alternatives.retain(|name| name != &main);
    let picked = if choice.is_empty() {
        best
    } else {
        Some(selected?)
    };
    if let Some(best) = picked {
        if !(1..=best.angles).contains(&angle) {
            return None;
        }
        let mut layout = Layout::default();
        let mut remaining = 16u64 << 20;
        for choices in best.clips {
            let index = if choices.len() == 1 {
                0
            } else {
                angle as usize - 1
            };
            let clip = choices.get(index)?;
            // Legacy images can contain only a zero-based, whole-file playlist.
            if info.is_empty() && clip.start == 0 {
                layout.append(clip.layout)?;
                continue;
            }
            let entry = info.get(&clip.name)?;
            remaining = remaining.checked_sub(entry.length)?;
            layout.append(&clip.trim(&entry.read(image)?)?)?;
        }
        layout.main = main.clone();
        layout.name = if choice.is_empty() {
            main
        } else {
            choice.to_owned()
        };
        return Some(Title {
            layout,
            angles: best.angles,
            alternatives,
        });
    }
    if angle != 1 || has_lists {
        return None;
    }
    let layout = files
        .into_iter()
        .filter(|(name, _)| bluray_number(name).is_some())
        .map(|(_, v)| v)
        .max_by_key(|v| v.length)?;
    Some(Title {
        layout,
        angles: 1,
        alternatives,
    })
}

fn section(data: &[u8], pointer: usize) -> Option<&[u8]> {
    let offset = integer(data, pointer)? as usize;
    data.get(offset + 4..)?
        .get(..integer(data, offset)? as usize)
}

impl Clip<'_> {
    fn trim(&self, info: &[u8]) -> Option<Layout> {
        if !matches!(info.get(..8)?, b"HDMV0100" | b"HDMV0200" | b"HDMV0300") {
            return None;
        }
        let packets = integer(info, 56)?;
        let sequence = section(info, 8)?;
        // Only a single continuous time base can be mapped without ambiguity.
        if u64::from(packets) * 192 != self.layout.length
            || *sequence.get(1)? != 1
            || *sequence.get(6)? != 1
            || *sequence.get(7)? != self.stc
            || integer(sequence, 2)? != 0
            || integer(sequence, 10)? != 0
        {
            return None;
        }
        let first = integer(sequence, 14)?;
        let last = integer(sequence, 18)?;
        if self.start < first || self.end > last {
            return None;
        }
        if self.start == first && self.end == last {
            return Some(self.layout.clone());
        }
        let cpi = section(info, 16)?;
        if cpi.get(1)? & 15 != 1 {
            return None;
        }
        let map = cpi.get(2..)?;
        let headers = map.get(2..2 + usize::from(*map.get(1)?) * 12)?;
        let video = headers
            .as_chunks::<12>()
            .0
            .iter()
            .find(|h| h[..2] == [0x10, 0x11])?;
        let n = (integer(video, 2)? >> 2 & 0xffff) as usize;
        let m = (integer(video, 4)? & 0x3ffff) as usize;
        let table = map.get(integer(video, 8)? as usize..)?;
        let fine_start = integer(table, 0)? as usize;
        if n == 0 || fine_start < 4 + n * 8 {
            return None;
        }
        let coarse = table.get(4..4 + n * 8)?;
        let fine = table.get(fine_start..fine_start + m * 4)?;
        let mut start = (self.start == first).then_some(0);
        let mut end = (self.end == last).then_some(packets);
        let mut previous = None;
        let mut index = 0;
        for (i, row) in coarse.as_chunks::<8>().0.iter().enumerate() {
            let head = integer(row, 0)?;
            if head as usize >> 14 != index {
                return None;
            }
            let next = if let Some(next) = coarse.get((i + 1) * 8..).filter(|s| !s.is_empty()) {
                integer(next, 0)? as usize >> 14
            } else {
                m
            };
            if next <= index || next > m {
                return None;
            }
            let base = integer(row, 4)? & !0x1ffff;
            for point in fine[index * 4..next * 4].as_chunks::<4>().0 {
                let value = integer(point, 0)?;
                // CPI stores 45 kHz timestamps without the low eight bits.
                let ticks = ((head & 0x3ffe) << 18) | ((value >> 17 & 0x7ff) << 8);
                let packet = base | (value & 0x1ffff);
                if packet >= packets || previous.is_some_and(|(t, p)| ticks <= t || packet <= p) {
                    return None;
                }
                previous = Some((ticks, packet));
                if self.start & !255 == ticks {
                    start.get_or_insert(packet);
                }
                if self.end & !255 == ticks {
                    end.get_or_insert(packet);
                }
            }
            index = next;
        }
        self.layout.range(
            u64::from(start?) * 192,
            u64::from(end?.checked_sub(start?)?) * 192,
        )
    }
}
