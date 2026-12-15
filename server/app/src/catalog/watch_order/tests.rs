use super::valid_page;

#[test]
fn accepts_one_distinct_page() {
    let lib = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    let ids: Vec<_> = (0..51)
        .map(|index| format!("aaaaaaaa-aaaa-aaaa-aaaa-{index:012}"))
        .collect();
    assert!(valid_page(lib, &ids[..50]));
    assert!(!valid_page(lib, &ids));
    assert!(!valid_page(lib, &[]));
    assert!(!valid_page(lib, &[lib.into(), lib.into()]));
    assert!(!valid_page("", &ids[..1]));
}
