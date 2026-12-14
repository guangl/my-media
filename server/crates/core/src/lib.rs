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
mod tests {
    use super::*;
    #[test]
    fn preserves_interactive_capacity() {
        let budget = Budget::new(2, 1);
        let bg = budget.try_acquire(true).unwrap();
        assert!(budget.try_acquire(true).is_none());
        assert_eq!(budget.available(), (2, 0));
        let _a = budget.try_acquire(false).unwrap();
        let _b = budget.try_acquire(false).unwrap();
        assert!(budget.try_acquire(false).is_none());
        drop(bg);
        assert_eq!(budget.available(), (1, 1));
    }
    #[test]
    fn foreground_can_borrow_idle_capacity() {
        let b = Budget::new(1, 1);
        let _a = b.try_acquire(false).unwrap();
        let c = b.try_acquire(false).unwrap();
        assert!(b.try_acquire(true).is_none());
        drop(c);
        assert!(b.try_acquire(true).is_some());
    }
}
