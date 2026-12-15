//! Select the longest playable Blu-ray playlist. PlayItems identify whole
//! transport streams; seamless branches may carry a different clip per angle.
use super::{Image, Layout, Title, bluray_number};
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
    clips: Vec<Vec<&'a Layout>>,
}

fn clip<'a>(item: &[u8], files: &'a BTreeMap<String, Layout>) -> Option<&'a Layout> {
    if item.get(5..9)? != b"M2TS" || !item[..5].iter().all(u8::is_ascii_digit) {
        return None;
    }
    files.get(&format!("{}.M2TS", std::str::from_utf8(&item[..5]).ok()?))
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
    if !(1..=128).contains(&items) {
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
        let ticks = integer(item, 16)?.checked_sub(integer(item, 12)?)?;
        if ticks == 0 {
            return None;
        }
        duration += u64::from(ticks);
        let mut choices = vec![clip(item, files)?];
        if item[10] & 16 != 0 {
            let n = *item.get(32)?;
            if !(2..=9).contains(&n) {
                return None;
            }
            for i in 0..usize::from(n - 1) {
                let start = 34 + 10 * i;
                choices.push(clip(item.get(start..start + 10)?, files)?);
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

impl Playlist<'_> {
    fn layout(&self, angle: u32) -> Option<Layout> {
        if angle > self.angles {
            return None;
        }
        let mut layout = Layout::default();
        for choices in &self.clips {
            layout.append(if choices.len() == 1 {
                choices[0]
            } else {
                *choices.get(angle.checked_sub(1)? as usize)?
            })?;
        }
        Some(layout)
    }
}

pub(super) fn select(
    image: &mut Image,
    files: BTreeMap<String, Layout>,
    lists: BTreeMap<String, Layout>,
    angle: u32,
) -> Option<Title> {
    let mut best: Option<Playlist<'_>> = None;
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
        if let Some(candidate) = list.read(image).and_then(|data| parse(&data, &files))
            && best
                .as_ref()
                .is_none_or(|prev| candidate.duration > prev.duration)
            && (1..=candidate.angles).all(|choice| candidate.layout(choice).is_some())
        {
            best = Some(candidate);
        }
    }
    if let Some(best) = best {
        return Some(Title {
            layout: best.layout(angle)?,
            angles: best.angles,
        });
    }
    if angle != 1 {
        return None;
    }
    let layout = files
        .into_iter()
        .filter(|(name, _)| bluray_number(name).is_some())
        .map(|(_, v)| v)
        .max_by_key(|v| v.length)?;
    Some(Title { layout, angles: 1 })
}
