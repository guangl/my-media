//! Read ISO 9660 and UDF disc images in place. Never mount an image or extract paths.
pub(crate) use layout::Layout;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

mod dvd;
mod layout;
pub(crate) mod native;
mod playlist;
mod udf;

const BLOCK: u64 = 2048;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Extent {
    pub(crate) start: u64,
    pub(crate) length: u64,
}

impl Extent {
    fn parse(record: &[u8], size: u64) -> Option<Self> {
        // Both endian copies must agree. Reject interleaved files and
        // extended attributes rather than seeking into adjacent entries.
        let field = |index| {
            let value = u32::from_le_bytes(record.get(index..index + 4)?.try_into().ok()?);
            (u32::from_be_bytes(record.get(index + 4..index + 8)?.try_into().ok()?) == value)
                .then_some(u64::from(value))
        };
        let start = field(2)? * BLOCK;
        let length = field(10)?;
        (length > 0 && start + length <= size && record[1] == 0 && record.get(26..28)? == [0, 0])
            .then_some(Self { start, length })
    }
}

struct Image {
    file: File,
    size: u64,
}

impl Image {
    fn read(&mut self, extent: Extent) -> Option<Vec<u8>> {
        if extent.length > 4 << 20 {
            return None;
        }
        self.file.seek(SeekFrom::Start(extent.start)).ok()?;
        let mut bytes = vec![0; extent.length as usize];
        self.file.read_exact(&mut bytes).ok()?;
        Some(bytes)
    }

    fn root(&mut self) -> Option<Extent> {
        for block in 16..48 {
            let descriptor = self.read(Extent {
                start: block * BLOCK,
                length: BLOCK,
            })?;
            if &descriptor[1..7] != b"CD001\x01" || descriptor[0] == 255 {
                return None;
            }
            if descriptor[0] == 1 && descriptor[128..132] == [0, 8, 8, 0] {
                return Extent::parse(&descriptor[156..], self.size);
            }
        }
        None
    }

    fn entries(&mut self, dir: &Layout, folders: bool) -> Option<BTreeMap<String, Layout>> {
        let bytes = dir.read(self)?;
        let mut result = BTreeMap::<String, Layout>::new();
        let mut continuation = None;
        for block in bytes.chunks(BLOCK as usize) {
            let mut rest = block;
            while let Some(&n) = rest.first().filter(|&&n| n != 0) {
                let record = rest.get(..usize::from(n))?;
                rest = &rest[usize::from(n)..];
                let name = record.get(33..33 + usize::from(*record.get(32)?))?;
                if (record[25] & 2 != 0) != folders || name == [0] || name == [1] {
                    continue;
                }
                let Ok(name) = std::str::from_utf8(name) else {
                    continue;
                };
                let name = name.trim_end_matches(";1").to_ascii_uppercase();
                if folders
                    && !matches!(
                        name.as_str(),
                        "AACS" | "AACS2" | "BDMV" | "STREAM" | "VIDEO_TS" | "PLAYLIST" | "CLIPINF"
                    )
                {
                    continue;
                }
                if !folders
                    && !(name.ends_with(".M2TS")
                        || name.ends_with(".IFO")
                        || name.ends_with(".VOB")
                        || name.ends_with(".MPLS")
                        || name.ends_with(".CLPI"))
                {
                    continue;
                }
                let extent = Layout::from(Extent::parse(record, self.size)?);
                if let Some(previous) = continuation.take() {
                    if name != previous {
                        return None;
                    }
                    result.get_mut(&name)?.append(&extent)?;
                } else if result.insert(name.clone(), extent).is_some() {
                    return None;
                }
                if record[25] & 128 != 0 {
                    continuation = Some(name);
                }
            }
        }
        continuation.is_none().then_some(result)
    }

    fn main_title(&mut self, angle: u32, choice: &str) -> Option<Title> {
        self.root()
            .and_then(|root| self.iso_title(root, angle, choice))
            .or_else(|| udf::title(self, angle, choice))
    }

    fn iso_title(&mut self, root: Extent, angle: u32, choice: &str) -> Option<Title> {
        let folders = self.entries(&root.into(), true)?;
        if let Some(bdmv) = folders.get("BDMV") {
            let dirs = self.entries(bdmv, true)?;
            let files = self.entries(dirs.get("STREAM")?, false)?;
            let lists = match dirs.get("PLAYLIST") {
                Some(dir) => self.entries(dir, false)?,
                None => BTreeMap::new(),
            };
            let info = match dirs.get("CLIPINF") {
                Some(dir) => self.entries(dir, false)?,
                None => BTreeMap::new(),
            };
            let mut title = playlist::select(self, files, lists, info, angle, choice)?;
            title.layout.bluray(
                folders.contains_key("AACS") || folders.contains_key("AACS2"),
                angle,
            )?;
            return Some(title);
        }
        let files = self.entries(folders.get("VIDEO_TS")?, false)?;
        dvd_title(self, files, angle, choice)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Title {
    pub(crate) layout: Layout,
    pub(crate) angles: u32,
    pub(crate) alternatives: Vec<String>,
}

fn dvd_title(
    image: &mut Image,
    files: BTreeMap<String, Layout>,
    angle: u32,
    choice: &str,
) -> Option<Title> {
    let mut titles = BTreeMap::<u32, Vec<(u32, Layout)>>::new();
    for (name, extent) in &files {
        if let Some((title, part)) = dvd_number(name) {
            titles
                .entry(title)
                .or_default()
                .push((part, extent.clone()));
        }
    }
    // BTreeMap iterates fixed-width VOB names in part order. A broken
    // title set must not displace a smaller, complete one.
    let mut valid: Vec<_> = titles
        .into_iter()
        .filter_map(|(set, parts)| {
            let mut layout = Layout::default();
            for (index, (part, extent)) in parts.into_iter().enumerate() {
                if part != index as u32 + 1 {
                    return None;
                }
                layout.append(&extent)?;
            }
            Some((set, layout))
        })
        .collect();
    valid.sort_by_key(|(_, layout)| std::cmp::Reverse(layout.length));
    let alternatives: Vec<_> = valid
        .iter()
        .skip(1)
        .map(|(set, _)| format!("VTS_{set:02}"))
        .collect();
    let index = if choice.is_empty() {
        0
    } else {
        alternatives.iter().position(|id| id == choice)? + 1
    };
    if valid.is_empty() {
        return None;
    }
    let main = format!("VTS_{:02}", valid[0].0);
    let (set, layout) = valid.swap_remove(index);
    if let Some(ifo) = files.get(&format!("VTS_{set:02}_0.IFO")) {
        let data = ifo.read(image)?;
        let mut selected = dvd::select(image, &data, &layout, angle)?;
        selected.alternatives = alternatives;
        selected.layout.main = main;
        selected.layout.dvd(image, set, &layout)?;
        return Some(selected);
    }
    let mut raw = layout.clone();
    raw.main = main;
    raw.dvd(image, set, &layout)?;
    (angle == 1).then_some(Title {
        layout: raw,
        angles: 1,
        alternatives,
    })
}

pub(crate) fn image(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("iso"))
}

pub(crate) async fn title(path: &str, angle: u32) -> Option<Title> {
    selected_title(path, angle, "").await
}

pub(crate) async fn selected_title(path: &str, angle: u32, choice: &str) -> Option<Title> {
    let choice = choice.to_owned();
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        let file = File::open(path).ok()?;
        let size = file.metadata().ok()?.len();
        Image { file, size }.main_title(angle.max(1), &choice)
    })
    .await
    .ok()?
}

fn bluray_number(name: &str) -> Option<u32> {
    let number = name.strip_suffix(".M2TS")?;
    (number.len() == 5 && number.bytes().all(|b| b.is_ascii_digit()))
        .then(|| number.parse().ok())?
}

fn dvd_number(name: &str) -> Option<(u32, u32)> {
    let (set, part) = name
        .strip_prefix("VTS_")?
        .strip_suffix(".VOB")?
        .split_once('_')?;
    if set.len() != 2 || part.len() != 1 {
        return None;
    }
    let title = set.parse().ok()?;
    let index = part.parse().ok()?;
    (title > 0 && index > 0).then_some((title, index))
}

pub(crate) fn chapter(path: &Path) -> Option<(String, String, String, String)> {
    let name = path.file_name()?.to_str()?.to_ascii_uppercase();
    let parent = path.parent()?;
    let folder = parent.file_name()?.to_str()?;
    let (directory, season, episode) = if folder.eq_ignore_ascii_case("STREAM")
        && parent.parent()?.file_name()?.eq_ignore_ascii_case("BDMV")
    {
        (parent.parent()?.parent()?, 1, bluray_number(&name)? + 1)
    } else if folder.eq_ignore_ascii_case("VIDEO_TS") {
        let (title, part) = dvd_number(&name)?;
        (parent.parent()?, title, part)
    } else {
        return None;
    };
    Some((
        directory.file_name()?.to_str()?.to_owned(),
        season.to_string(),
        episode.to_string(),
        String::new(),
    ))
}

#[cfg(test)]
mod tests;
