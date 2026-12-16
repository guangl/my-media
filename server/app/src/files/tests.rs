use super::bandwidth::Input;
use super::space::exclusive;
use super::{
    Action, Item,
    disk::{check_alias, destination, extracted, validate_template},
};
use crate::scanner;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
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

#[tokio::test]
async fn apportions_seek_reads_across_checks_of_the_same_library() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("movie.mp4");
    fs::write(&path, vec![7; 1048576]).unwrap();
    let stamp = format!("{}:0", scanner::version(&path.metadata().unwrap()));
    let start = |lease| {
        Input::start(
            "limited",
            lease,
            path.to_string_lossy().into_owned(),
            stamp.clone(),
            1,
        )
    };
    let a = start("first").await.unwrap();
    let b = start("second").await.unwrap();
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let read = async |input: &Input, range: &str| {
        let response = client
            .get(&input.url)
            .header("Range", range)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 206);
        assert_eq!(response.bytes().await.unwrap().as_ref(), vec![7; 524288]);
    };
    let began = Instant::now();
    tokio::join!(read(&a, "bytes=0-524287"), read(&b, "bytes=524288-"));
    assert!(began.elapsed() >= Duration::from_millis(700));
}

#[test]
fn discounts_shared_extents_only_for_complete_matching_reports() {
    let files = [
        (Path::new("/media/a file"), 512),
        (Path::new("/media/b"), 1024),
    ];
    let output =
        "Total Exclusive Set shared Filename\n1024 800 224 /media/a file\n1024 0 1024 /media/b\n";
    assert_eq!(exclusive(output, &files), Some(512));
    for wrong in [
        output.replace("800", "1200"),
        output.replace("/media/b", "/media/c"),
        output.replace("800", "-"),
        output.replace("1024 0 1024 /media/b\n", ""),
    ] {
        assert_eq!(exclusive(&wrong, &files), None);
    }
}
