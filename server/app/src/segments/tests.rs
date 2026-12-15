use super::fingerprint;

fn align(a: &[u64], b: &[u64]) -> Option<(f64, f64)> {
    fingerprint::align(a, b, false)
}

#[test]
fn aligns_visual_signatures_across_small_encoding_changes() {
    let mut a = vec![0; 16];
    a.extend((1..=80u64).map(|i| i.wrapping_mul(0x9876543210abcdef)));
    let b: Vec<_> = a[16..].iter().map(|i| i ^ 7).chain([0; 16]).collect();
    assert_eq!(fingerprint::align(&a, &b, true), Some((4., 24.)));
    assert_eq!(align(&a, &b), None);
}

#[test]
fn aligns_variable_intros_and_rejects_silence_and_duplicates() {
    let theme: Vec<u64> = (1..=80).map(|i| i * 379).collect();
    let mut first = vec![0; 16];
    first.extend(&theme);
    let mut second = vec![0; 32];
    second.extend(&theme);
    assert_eq!(align(&first, &second), Some((4., 24.)));
    assert_eq!(align(&second, &first), Some((8., 28.)));
    assert_eq!(align(&theme, &theme), None);
    assert_eq!(align(&[0; 100], &[0; 100]), None);
    assert_eq!(align(&[5; 100], &[5; 110]), None);
    assert_eq!(align(&[], &theme), None);
}
