//! Map file offsets to physical byte ranges without extracting the image.
use super::{Extent, Image};

#[derive(Clone, Debug, Default)]
pub(crate) struct Layout {
    pub(crate) parts: Vec<Extent>,
    pub(crate) length: u64,
}

impl From<Extent> for Layout {
    fn from(part: Extent) -> Self {
        Self {
            parts: vec![part],
            length: part.length,
        }
    }
}

impl Layout {
    fn push(&mut self, part: Extent) -> Option<()> {
        if part.length == 0
            || self
                .parts
                .iter()
                .any(|p| p.start < part.start + part.length && part.start < p.start + p.length)
        {
            return None;
        }
        self.length += part.length;
        if let Some(last) = self.parts.last_mut()
            && last.start + last.length == part.start
        {
            last.length += part.length;
        } else {
            if self.parts.len() >= 128 {
                return None;
            }
            self.parts.push(part);
        }
        Some(())
    }

    pub(super) fn append(&mut self, other: &Self) -> Option<()> {
        for part in &other.parts {
            self.push(*part)?;
        }
        Some(())
    }

    pub(crate) fn range(&self, mut start: u64, mut length: u64) -> Option<Self> {
        if start.checked_add(length)? > self.length || length == 0 {
            return None;
        }
        let mut result = Self::default();
        for part in &self.parts {
            if start >= part.length {
                start -= part.length;
                continue;
            }
            let take = length.min(part.length - start);
            result.push(Extent {
                start: part.start + start,
                length: take,
            })?;
            length -= take;
            if length == 0 {
                return Some(result);
            }
            start = 0;
        }
        None
    }

    pub(super) fn read(&self, image: &mut Image) -> Option<Vec<u8>> {
        if self.length > 4 << 20 {
            return None;
        }
        let mut data = Vec::with_capacity(self.length as usize);
        for part in &self.parts {
            data.extend(image.read(*part)?);
        }
        Some(data)
    }

    pub(crate) fn input(&self, path: &str) -> Option<String> {
        if let [part] = self.parts.as_slice() {
            return Some(part.input(path));
        }
        // concat opens one file per range. Never allow a filename to add an input.
        if self.parts.is_empty()
            || path.contains('|')
            || (path.len() + 64) * self.parts.len() > 120_000
        {
            return None;
        }
        Some(format!(
            "concat:{}",
            self.parts
                .iter()
                .map(|part| part.input(path))
                .collect::<Vec<_>>()
                .join("|")
        ))
    }
}
