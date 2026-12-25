use super::{key, local::work_directory, parse};
use std::path::Path;

#[test]
fn keeps_artwork_within_the_work_folder() {
    let root = "/media";
    for path in [
        "/media/show/Season 2/a.mkv",
        "/media/show/a.mkv",
        "/media/show/Extras/a.mp4",
    ] {
        assert_eq!(work_directory(path, root), Some(Path::new("/media/show")));
    }
    assert_eq!(work_directory("/media/file.mp4", root), None);
    assert_eq!(work_directory("/media2/show/file.mp4", root), None);
    assert_eq!(
        work_directory("/media/Season 1/a.mkv", root),
        Some(Path::new("/media/Season 1"))
    );
}

#[test]
fn only_known_variants_are_public() {
    let id = "a".repeat(64);
    for width in ["240", "480", "960", "1440"] {
        assert_eq!(parse(&key(&id, width)), Some((id.as_str(), width)));
    }
    for bad in [
        key("../file", "480"),
        key(&id, "10000"),
        key(&"g".repeat(64), "480"),
        format!("{}.tmp", key(&id, "240")),
    ] {
        assert!(parse(&bad).is_none());
    }
}
