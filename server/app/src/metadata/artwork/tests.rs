use super::valid;

#[test]
fn restricts_provider_paths_to_known_sizes_and_images() {
    assert!(valid("w1280", "Ab-1_2.jpg"));
    assert!(!valid("..", "a.jpg"));
    for path in [
        "../a.jpg",
        "demo.jpg?token=1",
        "a.svg",
        "a/b.jpg",
        "a%2fb.png",
    ] {
        assert!(!valid("w500", path));
    }
}
