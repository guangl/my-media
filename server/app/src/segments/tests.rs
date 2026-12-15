use super::fingerprint;

fn align(a: &[u64], b: &[u64]) -> Option<(f64, f64)> {
    fingerprint::align(a, b, false).map(|(start, end, _)| (start, end))
}

#[test]
fn aligns_visual_signatures_across_small_encoding_changes() {
    let mut a = vec![0; 16];
    a.extend((1..=80u64).map(|i| i.wrapping_mul(0x9876543210abcdef)));
    let b: Vec<_> = a[16..].iter().map(|i| i ^ 7).chain([0; 16]).collect();
    assert_eq!(fingerprint::align(&a, &b, true), Some((4., 24., false)));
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

// Matching music before and after a mix change, with half of the middle
// fingerprints still within the original audio tolerance.
fn mixed_theme() -> (Vec<u64>, Vec<u64>) {
    let mut a = vec![0; 16];
    a.extend((1..=80u64).map(|i| (i * 40503) & 0xffff));
    let mut b = a[16..].to_vec();
    for (i, value) in b[28..52].iter_mut().enumerate() {
        *value ^= [0xff, 0xff, 1, 2][i % 4];
    }
    b.extend([0; 16]);
    (a, b)
}

#[test]
fn recovers_interrupted_audio_only_on_the_same_diagonal() {
    let (a, mut b) = mixed_theme();
    assert_eq!(fingerprint::align(&a, &b, false), Some((4., 24., true)));
    assert_eq!(align(&b, &a), Some((0., 20.)));
    assert_eq!(fingerprint::align(&a, &b, true), None);
    assert_eq!(align(&a[16..], &b[..80]), None);
    b.insert(52, 0xff);
    assert_eq!(align(&a, &b), None);
}

#[test]
fn rejects_unrelated_or_silent_middle_and_isolated_matches() {
    let (a, b) = mixed_theme();
    for replacement in [0, 0xffff] {
        let mut unrelated = b.clone();
        unrelated[28..52].fill(replacement);
        assert_eq!(align(&a, &unrelated), None);
    }
    let mut silence = b.clone();
    silence[31] = 0;
    assert_eq!(align(&a, &silence), None);
    // Neither a single run nor two short clips count for twelve seconds.
    assert_eq!(align(&a, &b[..52]), None);
    assert_eq!(align(&a, &b[..70]), None);
    assert_eq!(align(&a[21..], &b[..76]), None);
}

#[test]
fn rejects_stationary_audio_on_either_side_of_an_overlay() {
    for range in [0..28, 52..80] {
        let (mut a, mut b) = mixed_theme();
        a[16 + range.start..16 + range.end].fill(0x1234);
        b[range].fill(0x1234);
        assert_eq!(align(&a, &b), None);
    }
}

#[test]
fn rejects_sparse_or_prolonged_gaps_even_when_both_flanks_match() {
    // XOR masks 1 and 3 stand for a near-match and a miss respectively.
    let mut unrelated_scene = vec![1; 24];
    unrelated_scene[8..14].fill(3);
    for (side, masks) in [
        (28, [3, 3, 3, 1].repeat(6)),  // less than half near-match
        (28, unrelated_scene),         // 1.5 seconds of consecutive misses
        (24, [3, 3, 1, 1].repeat(9)),  // gap exceeds two thirds of matched length
        (36, [3, 3, 1, 1].repeat(11)), // more than ten seconds
    ] {
        let mut a = vec![0; 16];
        a.extend((1..=(side * 2 + masks.len()) as u64).map(|i| (i * 40503) & 0xffff));
        let mut b = a.clone();
        for (value, mask) in b[16 + side..].iter_mut().zip(masks) {
            *value ^= mask;
        }
        assert_eq!(align(&a, &b), None);
    }
}
