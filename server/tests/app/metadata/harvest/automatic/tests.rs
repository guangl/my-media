use super::{Decisions, decision};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[test]
fn decision_cache_reuses_full_entries_and_expires_old_choices() {
    let mut decisions = Decisions::new();
    let key = |n: u16| blake3::hash(&n.to_be_bytes());
    let first = decision(&mut decisions, key(0));
    for n in 1..512 {
        decision(&mut decisions, key(n));
    }
    assert_eq!(decisions.len(), 512);
    assert!(Arc::ptr_eq(&first, &decision(&mut decisions, key(0))));
    decision(&mut decisions, key(512));
    assert_eq!(decisions.len(), 1);
    let old = decision(&mut decisions, key(512));
    decisions.get_mut(&key(512)).unwrap().0 = Instant::now() - Duration::from_secs(301);
    assert!(!Arc::ptr_eq(&old, &decision(&mut decisions, key(512))));
}
