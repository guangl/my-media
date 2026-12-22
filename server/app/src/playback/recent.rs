use super::Session;
use axum::body::Bytes;
use std::collections::VecDeque;
use std::sync::{Arc, LazyLock, Mutex, Weak};

const CAPACITY: usize = 64 << 20;
pub(super) const MAX_SEGMENT: usize = 24 << 20;
pub(super) static RECENT: LazyLock<Mutex<Recent>> = LazyLock::new(Mutex::default);

struct Part {
    owner: Weak<Session>,
    index: usize,
    bytes: Bytes,
}

#[derive(Default)]
pub(super) struct Recent(VecDeque<Part>);

impl Recent {
    pub(super) fn get(&mut self, session: &Arc<Session>, index: usize) -> Option<Bytes> {
        let owner = Arc::downgrade(session);
        let position = self
            .0
            .iter()
            .position(|p| p.index == index && p.owner.ptr_eq(&owner))?;
        let part = self.0.remove(position)?;
        let bytes = part.bytes.clone();
        self.0.push_back(part);
        Some(bytes)
    }

    pub(super) fn insert(&mut self, session: &Arc<Session>, index: usize, bytes: Bytes) {
        if bytes.is_empty() || bytes.len() > MAX_SEGMENT {
            return;
        }
        let owner = Arc::downgrade(session);
        self.0.retain(|p| {
            p.owner.strong_count() > 0 && !(p.index == index && p.owner.ptr_eq(&owner))
        });
        let mut size = bytes.len() + self.0.iter().map(|p| p.bytes.len()).sum::<usize>();
        while size > CAPACITY || self.0.len() >= 128 {
            size -= self.0.pop_front().unwrap().bytes.len();
        }
        self.0.push_back(Part {
            owner,
            index,
            bytes,
        });
    }
}
