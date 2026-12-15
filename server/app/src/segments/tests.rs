use super::audio::align;

#[test]
fn aligns_variable_intros_and_rejects_silence_and_duplicates() {
    let theme: Vec<u16> = (1..=80).map(|i| i * 379).collect();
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
