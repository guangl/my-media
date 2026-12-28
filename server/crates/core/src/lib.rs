//! Keep capacity for user-facing work even when the background queue is full.
use tokio::sync::{Semaphore, SemaphorePermit};

pub struct Budget {
    total: Semaphore,
    background: Semaphore,
}

pub struct Permit<'a> {
    _all: SemaphorePermit<'a>,
    _background: Option<SemaphorePermit<'a>>,
}

impl Budget {
    pub fn new(reserved: usize, background: usize) -> Self {
        assert!(reserved > 0);
        Self {
            total: Semaphore::new(reserved + background),
            background: Semaphore::new(background),
        }
    }
    pub fn try_acquire(&self, background: bool) -> Option<Permit<'_>> {
        let bg = if background {
            Some(self.background.try_acquire().ok()?)
        } else {
            None
        };
        Some(Permit {
            _all: self.total.try_acquire().ok()?,
            _background: bg,
        })
    }
    pub fn available(&self) -> (usize, usize) {
        let total = self.total.available_permits();
        (total, total.min(self.background.available_permits()))
    }
}

#[cfg(test)]
#[path = "../../../tests/crates/core/tests.rs"]
mod tests;
