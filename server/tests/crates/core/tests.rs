use super::Budget;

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
