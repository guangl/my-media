//! Read ISO 9660 and UDF disc images in place. Never mount an image or extract paths.
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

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

    fn append(&mut self, next: Self) -> Option<()> {
        if self.start + self.length != next.start {
            return None;
        }
        self.length += next.length;
        Some(())
    }

    pub(crate) fn input(self, path: &str) -> String {
        format!(
            "subfile,,start,{},end,{},,:{path}",
            self.start,
            self.start + self.length
        )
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

    fn entries(&mut self, dir: Extent, folders: bool) -> Option<BTreeMap<String, Extent>> {
        let bytes = self.read(dir)?;
        let mut result = BTreeMap::<String, Extent>::new();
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
                if folders && !matches!(name.as_str(), "BDMV" | "STREAM" | "VIDEO_TS") {
                    continue;
                }
                if !folders && !(name.ends_with(".M2TS") || name.ends_with(".VOB")) {
                    continue;
                }
                let extent = Extent::parse(record, self.size)?;
                if let Some(previous) = continuation.take() {
                    if name != previous {
                        return None;
                    }
                    result.get_mut(&name)?.append(extent)?;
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

    fn main_title(&mut self) -> Option<Extent> {
        if let Some(root) = self.root() {
            self.iso_title(root)
        } else {
            udf::title(self)
        }
    }

    fn iso_title(&mut self, root: Extent) -> Option<Extent> {
        let folders = self.entries(root, true)?;
        if let Some(bdmv) = folders.get("BDMV") {
            let stream = self.entries(*bdmv, true)?.remove("STREAM")?;
            return bluray_title(self.entries(stream, false)?);
        }
        dvd_title(self.entries(*folders.get("VIDEO_TS")?, false)?)
    }
}

fn bluray_title(files: BTreeMap<String, Extent>) -> Option<Extent> {
    files
        .into_iter()
        .filter(|(name, _)| bluray_number(name).is_some())
        .map(|(_, v)| v)
        .max_by_key(|v| v.length)
}

fn dvd_title(files: BTreeMap<String, Extent>) -> Option<Extent> {
    let mut titles = BTreeMap::<u32, Vec<(u32, Extent)>>::new();
    for (name, extent) in files {
        if let Some((title, part)) = dvd_number(&name) {
            titles.entry(title).or_default().push((part, extent));
        }
    }
    let parts = titles
        .into_values()
        .max_by_key(|parts| parts.iter().map(|(_, v)| v.length).sum::<u64>())?;
    let mut result = parts.first()?.1;
    if parts[0].0 != 1 {
        return None;
    }
    for (index, (part, extent)) in parts.into_iter().enumerate().skip(1) {
        if part != index as u32 + 1 {
            return None;
        }
        result.append(extent)?;
    }
    Some(result)
}

pub(crate) fn image(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("iso"))
}

pub(crate) async fn title(path: &str) -> Option<Extent> {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        let file = File::open(path).ok()?;
        let size = file.metadata().ok()?.len();
        Image { file, size }.main_title()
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

pub(super) fn chapter(path: &Path) -> Option<(String, String, String, String)> {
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
