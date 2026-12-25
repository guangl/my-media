//! Map file offsets to physical byte ranges without extracting the image.
use super::{Extent, Image, native::Native};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub(crate) struct Layout {
    pub(crate) parts: Vec<Extent>,
    pub(crate) length: u64,
    pub(crate) native: Option<Native>,
    pub(crate) main: String,
    pub(crate) name: String,
    physical: BTreeMap<u64, u64>,
    offsets: Vec<u64>,
}

impl From<Extent> for Layout {
    fn from(part: Extent) -> Self {
        Self {
            parts: vec![part],
            length: part.length,
            physical: BTreeMap::from([(part.start, part.start.saturating_add(part.length))]),
            offsets: vec![0],
            ..Self::default()
        }
    }
}

impl Layout {
    fn push(&mut self, part: Extent) -> Option<()> {
        let end = part.start.checked_add(part.length)?;
        let length = self.length.checked_add(part.length)?;
        if part.length == 0
            || self
                .physical
                .range(..end)
                .next_back()
                .is_some_and(|(_, &prev)| prev > part.start)
        {
            return None;
        }
        if let Some(last) = self.parts.last_mut()
            && last.start + last.length == part.start
        {
            last.length += part.length;
            self.physical.insert(last.start, end);
        } else {
            self.physical.insert(part.start, end);
            self.offsets.push(self.length);
            self.parts.push(part);
        }
        self.length = length;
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
        let index = self
            .offsets
            .partition_point(|&pos| pos <= start)
            .checked_sub(1)?;
        start -= self.offsets[index];
        for part in &self.parts[index..] {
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
}
