use super::{
    Action, Item,
    disk::{check_alias, destination, extracted, validate_template},
};
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use tempfile::tempdir;

#[test]
fn rejects_aliases_before_changing_a_shared_inode() {
    let dir = tempdir().unwrap();
    let first = dir.path().join("first.mp4");
    let alias = dir.path().join("second.mp4");
    let copy = dir.path().join("copy.mp4");
    fs::write(&first, b"movie").unwrap();
    fs::hard_link(&first, &alias).unwrap();
    fs::copy(&first, &copy).unwrap();
    let first = first.metadata().unwrap();
    let alias = alias.metadata().unwrap();
    let copy = copy.metadata().unwrap();

    for action in [Action::Delete, Action::Link, Action::Move] {
        let mut seen = HashSet::new();
        check_alias(action, &mut seen, &first).unwrap();
        check_alias(action, &mut seen, &copy).unwrap();
        assert!(check_alias(action, &mut seen, &alias).is_err());
    }
    let mut seen = HashSet::new();
    check_alias(Action::Copy, &mut seen, &first).unwrap();
    check_alias(Action::Copy, &mut seen, &alias).unwrap();
}

#[test]
fn templates_respect_metadata_boundaries_and_preserve_legacy_names() {
    let mut item = Item {
        tracks: Default::default(),
        id: String::new(),
        root: "/media".into(),
        roots: vec![],
        path: "[Fans] Film.1080p.HEVC.mp4".into(),
        fingerprint: String::new(),
        title: "Film{year}".into(),
        year: "2024".into(),
        season: "01".into(),
        episode: "02".into(),
        naming: "{title}".into(),
        quality: "1080p".into(),
        valid: true,
    };
    let dir = Path::new("/out");
    assert_eq!(
        destination(&item, dir).unwrap(),
        dir.join("Film{year}/Season 01/[Fans] Film{year}.S01E02.1080p.HEVC")
    );
    for (template, expected) in [
        (
            "{title} ({year})/S{season}/{group} E{episode}",
            "Film{year} (2024)/S01/Fans E02",
        ),
        ("{title}/{title}{clean}", "Film{year}/Film{year}.S01E02"),
        ("{title}/{episode} {tags}", "Film{year}/02 1080p.HEVC"),
    ] {
        item.naming = template.into();
        assert_eq!(destination(&item, dir).unwrap(), dir.join(expected));
    }
    for bad in [
        "../{title}",
        "/{title}",
        "{title}//X",
        "{title}/{bad}",
        "{title}/..",
        "{title}{",
    ] {
        assert!(validate_template(bad).is_err());
    }
    item.naming = "{title}/{year}/A".into();
    item.year = "../outside".into();
    assert!(destination(&item, dir).is_err());
}

#[test]
fn only_recognizes_owned_extraction_suffixes() {
    let id = "f0ffbc18-0557-44f0-b28e-e42769f78de4";
    assert!(extracted(&format!(".zh-cn.{id}-s1.srt")));
    assert!(extracted(&format!(".jpn.{id}-a12.mka")));
    for suffix in [
        ".en.commentary.mka",
        ".zh.user-s1.ass",
        ".zh.000-s1.sup",
        ".en.notes.srt",
    ] {
        assert!(!extracted(suffix));
    }
    assert!(!extracted(&format!(".en.{id}-a1.srt")));
}
