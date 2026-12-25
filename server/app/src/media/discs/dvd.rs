//! DVD-Video title sets. PGC offsets are byte-relative; cell addresses
//! refer to 2048-byte sectors in the concatenated VTS title VOBs.
use super::{BLOCK, Image, Layout, Title};

fn word(data: &[u8], offset: usize) -> Option<usize> {
    Some(usize::from(u16::from_be_bytes(
        data.get(offset..offset + 2)?.try_into().ok()?,
    )))
}
fn number(data: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from(u32::from_be_bytes(
        data.get(offset..offset + 4)?.try_into().ok()?,
    )))
}

pub(super) fn select(image: &mut Image, ifo: &[u8], vobs: &Layout, angle: u32) -> Option<Title> {
    if !ifo.starts_with(b"DVDVIDEO-VTS") || !(1..=9).contains(&angle) {
        return None;
    }
    let table = ifo.get((number(ifo, 0xcc)? * BLOCK) as usize..)?;
    let table = table.get(..=number(table, 4)? as usize)?;
    let count = word(table, 0)?;
    // Pick the same program chain for every angle, independent of encoded size.
    if !(1..=999).contains(&count) {
        return None;
    }
    let pgc = (0..count)
        .filter_map(|idx| {
            let offset = number(table, 12 + 8 * idx)? as usize;
            if offset < 8 + 8 * count {
                return None;
            }
            let pgc = table.get(offset..)?;
            let duration = pgc.get(4..8)?;
            (pgc[2] > 0 && pgc[3] > 0).then_some((duration, pgc))
        })
        .max_by_key(|(time, _)| *time)?
        .1;
    let cells = word(pgc, 232)?;
    let positions = word(pgc, 234)?;
    if cells < 236 {
        return None;
    }
    let mut layout = Layout::default();
    let mut angles = None;
    let mut group = 0;
    let mut budget = 65536usize;
    for index in 0..usize::from(pgc[3]) {
        let offset = cells + index * 24;
        let cell = pgc.get(offset..offset + 24)?;
        let flags = cell[0];
        let mode = flags >> 6;
        let kind = (flags >> 4) & 3;
        match (kind, mode, group) {
            (0, 0, 0) => {}
            (1, 1, 0) => group = 1,
            (1, 2 | 3, 1..=8) => group += 1,
            _ => return None,
        }
        let selected = group == 0 || group == angle;
        if mode == 3 {
            if angles.is_some_and(|n| n != group) {
                return None;
            }
            angles = Some(group);
            group = 0;
        }
        let mut start = number(cell, 8)?;
        let end = number(cell, 20)? + 1;
        if start >= end || end * BLOCK > vobs.length {
            return None;
        }
        if !selected {
            continue;
        }
        if flags & 4 == 0 {
            layout.append(&vobs.range(start * BLOCK, (end - start) * BLOCK)?)?;
            continue;
        }
        // Interleaved cells overlap. Only append VOBUs with matching
        // navigation-pack VOB and cell identifiers.
        if positions < 236 {
            return None;
        }
        let pos = positions + index * 4;
        let before = layout.length;
        while start < end {
            budget = budget.checked_sub(1)?;
            let nav = vobs.range(start * BLOCK, BLOCK)?.read(image)?;
            if nav.get(1024..1028)? != [0, 0, 1, 0xbf] || nav[1030] != 1 {
                return None;
            }
            let dsi = &nav[1031..];
            let blocks = number(dsi, 8)? + 1;
            if start + blocks > end {
                return None;
            }
            if word(dsi, 24)? == word(pgc, pos)? && dsi[27] == *pgc.get(pos + 3)? {
                layout.append(&vobs.range(start * BLOCK, blocks * BLOCK)?)?;
            }
            start += blocks;
        }
        if layout.length == before {
            return None;
        }
    }
    let angles = angles.unwrap_or(1);
    (group == 0 && angle <= angles && layout.length > 0).then_some(Title {
        layout,
        angles,
        alternatives: vec![],
    })
}
