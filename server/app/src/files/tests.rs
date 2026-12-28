use super::{
    Action, Item, Plan,
    deep::{cpu_pause, outcome, record_ebml},
    disk::{
        apply, check_plan, companions::extracted, directory, intake, naming::destination, plan,
        relocate, validate_template, validation::check_alias,
    },
    duplicates::{compare_tracks, hash_contents},
    space::exclusive,
};
use crate::media::bandwidth::Input;
use crate::media::{self, version};
use serde_json::json;
use std::collections::HashSet;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{tempdir, tempdir_in};

#[test]
fn deep_cpu_accounts_for_idle_time_and_low_quotas() {
    assert_eq!(cpu_pause(0.1, 0.2, 50).as_millis(), 0);
    assert_eq!(cpu_pause(0.2, 0.2, 50).as_millis(), 200);
    assert_eq!(cpu_pause(0.5, 0.2, 1).as_millis(), 49_800);
}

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
fn restores_a_replacement_instead_of_unlinking_it() {
    let root = tempdir().unwrap();
    let path = root.path().canonicalize().unwrap();
    let parent = directory(&path).unwrap();
    let src = path.join("film");
    fs::write(&src, b"original").unwrap();
    let before = src.metadata().unwrap();
    fs::rename(&src, path.join("moved")).unwrap();
    fs::write(&src, b"new file").unwrap();
    let rename = || {
        relocate(
            &parent,
            OsStr::new("film"),
            &parent,
            OsStr::new("stage"),
            &before,
        )
    };
    assert!(rename().is_err());
    assert_eq!(fs::read(&src).unwrap(), b"new file");
    assert!(!path.join("stage").exists());
    fs::write(path.join("stage"), b"occupied").unwrap();
    assert!(rename().is_err());
    assert_eq!(fs::read(path.join("stage")).unwrap(), b"occupied");
    assert_eq!(fs::read(&src).unwrap(), b"new file");
}

#[test]
fn keeps_the_open_parent_when_an_ancestor_becomes_a_symlink() {
    let root = tempdir().unwrap();
    let path = root.path().canonicalize().unwrap();
    let src = path.join("folder/child");
    let outside = path.join("other/child");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(src.join("film"), b"original").unwrap();
    fs::write(outside.join("film"), b"unrelated").unwrap();
    let before = src.join("film").metadata().unwrap();
    let parent = directory(&src).unwrap();
    fs::rename(path.join("folder"), path.join("previous")).unwrap();
    symlink(path.join("other"), path.join("folder")).unwrap();
    assert!(directory(&src).is_err());
    relocate(
        &parent,
        OsStr::new("film"),
        &parent,
        OsStr::new("stage"),
        &before,
    )
    .unwrap();
    assert_eq!(
        fs::read(path.join("previous/child/stage")).unwrap(),
        b"original"
    );
    assert_eq!(fs::read(outside.join("film")).unwrap(), b"unrelated");
    assert!(!outside.join("stage").exists());
}

#[test]
fn compares_distinct_track_labels_per_file_and_flags_older_scans() {
    let mut files = [
        json!({"info":{"trackLabels":["音轨 aac","音轨 aac","内封字幕 ass"],"sidecar":"unknown"}}),
        json!({"info":{"trackLabels":["内封字幕 ass"],"sidecar":"unknown"}}),
        json!({"info":null}),
    ];
    compare_tracks(&mut files);
    assert_eq!(files[0]["warnings"], json!(["本组仅此文件标有音轨 aac"]));
    assert_eq!(files[1]["warnings"], json!([]));
    assert_eq!(
        files[2]["warnings"],
        json!(["缺少轨道明细，请先核对原文件"])
    );
}

// check_root reads process-wide settings. Only the child gets the test roots,
// so concurrent tests never see a changed environment or working directory.
fn in_library(test: fn(&Path)) {
    const CHILD: &str = "MYMEDIA_DISK_TEST_CHILD";
    if let Some(parent) = env::var_os(CHILD) {
        let library = tempdir_in(parent).unwrap();
        test(library.path());
        return;
    }
    let base = tempdir().unwrap();
    let root = base.path().canonicalize().unwrap();
    let data = root.join("data");
    let media = root.join("media");
    fs::create_dir(&data).unwrap();
    fs::create_dir(&media).unwrap();
    let output = Command::new(env::current_exe().unwrap())
        .arg("--exact")
        .arg(thread::current().name().unwrap())
        .env(CHILD, &media)
        .env("MYMEDIA_MEDIA_ROOT", &media)
        .env("MYMEDIA_DATA_DIR", data)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{output:?}"
    );
}

fn film(root: &Path, name: &str) -> Item {
    let path = root.join(name);
    let fingerprint = format!("{}:0", version(&path.metadata().unwrap()));
    Item {
        subscription: Default::default(),
        preserve_stem: false,
        scope_conflict: false,
        tracks: Default::default(),
        id: "first".into(),
        root: root.to_owned(),
        roots: vec![root.to_str().unwrap().into()],
        path,
        fingerprint,
        title: "Lake".into(),
        year: "2025".into(),
        season: "01".into(),
        episode: "02".into(),
        naming: "{title}.{year}".into(),
        quality: String::new(),
        valid: true,
    }
}

fn preview(item: Item, action: Action) -> Plan {
    Plan {
        subscriptions: vec![],
        roots: item.roots.clone(),
        action,
        files: plan(vec![item], action, 0).unwrap(),
    }
}

#[test]
fn copies_only_owned_sidecars_and_preserves_the_source() {
    in_library(|root| {
        let stem = "[Team] Lake.1080p.hevc";
        let video = format!("{stem}.mp4");
        let subs = root.join("Subs");
        fs::create_dir(&subs).unwrap();
        for suffix in [
            ".mp4",
            ".nfo",
            "-poster.jpg",
            ".en.mkv",
            ".en.srt",
            ".extra.ass",
        ] {
            fs::write(root.join(format!("{stem}{suffix}")), suffix).unwrap();
        }
        fs::write(subs.join(format!("{stem}.zh.forced.ass")), b"lyrics").unwrap();
        let batch = preview(film(root, &video), Action::Copy);
        assert_eq!(batch.files.len(), 4);
        check_plan(&batch, &[]).unwrap();
        let dir = root.join("Lake/Season 01");
        for source in &batch.files {
            let copied = apply(&batch, source, &[], ".mymedia-copy", None).unwrap();
            assert_eq!(
                fs::read(&source.path).unwrap(),
                fs::read(&copied.path).unwrap()
            );
            assert_ne!(
                source.path.metadata().unwrap().ino(),
                copied.path.metadata().unwrap().ino()
            );
            assert!(copied.target.is_none());
            assert!(!dir.join(".mymedia-copy").exists());
        }
        for suffix in [".mp4", ".nfo", "-poster.jpg", ".zh.forced.ass"] {
            assert!(
                dir.join(format!("[Team] Lake.2025.S01E02.1080p.hevc{suffix}"))
                    .is_file()
            );
        }
        assert!(check_plan(&batch, &[]).is_err());
        assert!(plan(vec![film(root, &video)], Action::Copy, 0).is_err());
    });
}

#[test]
fn rolls_back_incomplete_copy_without_touching_existing_staging_entries() {
    in_library(|root| {
        let source = root.join("input.mp4");
        fs::write(&source, b"movie").unwrap();
        let plan = preview(film(root, "input.mp4"), Action::Copy);
        let file = &plan.files[0];
        let dest = file.target.as_ref().unwrap();
        let stage = dest.parent().unwrap().join(".mymedia-copy");
        let mut incomplete = file.clone();
        incomplete.bytes += 1;
        assert!(apply(&plan, &incomplete, &[], ".mymedia-copy", None).is_err());
        assert!(!dest.exists() && !stage.exists());
        assert_eq!(fs::read(&source).unwrap(), b"movie");
        fs::create_dir(&stage).unwrap();
        fs::write(stage.join("copy"), b"leftover").unwrap();
        assert!(apply(&plan, file, &[], ".mymedia-copy", None).is_err());
        assert!(!dest.exists());
        assert_eq!(fs::read(stage.join("copy")).unwrap(), b"leftover");
        apply(&plan, file, &[], ".mymedia-retry", None).unwrap();
        assert_eq!(fs::read(dest).unwrap(), b"movie");
        assert_eq!(fs::read(stage.join("copy")).unwrap(), b"leftover");
    });
}

#[test]
fn undo_link_removes_only_the_new_name() {
    in_library(|root| {
        let source = root.join("input.mp4");
        fs::write(&source, b"old").unwrap();
        let old = preview(film(root, "input.mp4"), Action::Delete);
        fs::write(&source, b"data").unwrap();
        let link = preview(film(root, "input.mp4"), Action::Link);
        let alias = apply(&link, &link.files[0], &[], ".mymedia-link", None).unwrap();
        assert_eq!(alias.links, 2);
        assert_eq!(
            alias.path.metadata().unwrap().ino(),
            source.metadata().unwrap().ino()
        );
        assert!(check_plan(&old, &[]).is_err());
        let undo = Plan {
            subscriptions: vec![],
            roots: link.roots,
            action: Action::Delete,
            files: vec![alias],
        };
        check_plan(&undo, &[]).unwrap();
        apply(&undo, &undo.files[0], &[], ".mymedia-delete", None).unwrap();
        assert_eq!(source.metadata().unwrap().nlink(), 1);
        assert_eq!(fs::read(&source).unwrap(), b"data");
        assert!(!undo.files[0].path.exists());
        assert!(check_plan(&undo, &[]).is_err());
    });
}

#[test]
fn refuses_protected_or_replaced_directories_and_unsafe_manifest_paths() {
    in_library(|root| {
        let src = root.join("input.mp4");
        fs::write(&src, b"data").unwrap();
        let anchor = root.join("Lake");
        fs::create_dir(&anchor).unwrap();
        let mut batch = preview(film(root, "input.mp4"), Action::Move);
        assert!(check_plan(&batch, std::slice::from_ref(&src)).is_err());
        assert!(check_plan(&batch, std::slice::from_ref(&anchor)).is_err());
        let original = batch.files[0].clone();
        batch.files[0].target = Some(anchor.join("../escaped.mp4"));
        assert!(check_plan(&batch, &[]).is_err());
        batch.files[0] = original;
        fs::rename(&anchor, root.join("previous")).unwrap();
        fs::create_dir(&anchor).unwrap();
        assert!(apply(&batch, &batch.files[0], &[], ".mymedia-move", None).is_err());
        assert_eq!(anchor.read_dir().unwrap().count(), 0);
        fs::remove_dir(&anchor).unwrap();
        fs::rename(root.join("previous"), &anchor).unwrap();
        symlink(root, anchor.join("Season 01")).unwrap();
        assert!(check_plan(&batch, &[]).is_err());
        fs::remove_file(anchor.join("Season 01")).unwrap();
        fs::rename(&src, root.join("original")).unwrap();
        symlink(root.join("original"), &src).unwrap();
        assert!(check_plan(&batch, &[]).is_err());
        batch.roots.clear();
        assert!(check_plan(&batch, &[]).is_err());
        assert_eq!(fs::read(&src).unwrap(), b"data");
    });
}

#[test]
fn rejects_duplicate_inputs_invalid_names_and_noop_moves() {
    in_library(|root| {
        let src = "input.mp4";
        fs::write(root.join(src), b"data").unwrap();
        assert!(plan(vec![film(root, src), film(root, src)], Action::Delete, 0).is_err());
        for bad in [
            "  ",
            ".private",
            "../escape",
            "slash/name",
            "back\\slash",
            "line\nbreak",
            &"长".repeat(86),
        ] {
            let mut item = film(root, src);
            item.title = bad.into();
            assert!(plan(vec![item], Action::Copy, 0).is_err());
        }
        let moved = preview(film(root, src), Action::Move);
        let result = apply(&moved, &moved.files[0], &[], ".mymedia-move", None).unwrap();
        let name = result.path.strip_prefix(root).unwrap().to_str().unwrap();
        assert!(plan(vec![film(root, name)], Action::Move, 0).is_err());
        let undo = Plan {
            subscriptions: vec![],
            roots: moved.roots,
            action: Action::Move,
            files: vec![result],
        };
        check_plan(&undo, &[]).unwrap();
        let restored = apply(&undo, &undo.files[0], &[], ".mymedia-undo", None).unwrap();
        assert_eq!(restored.path, root.join(src));
        assert_eq!(fs::read(restored.path).unwrap(), b"data");
    });
}

#[test]
fn restores_a_directory_that_replaced_the_planned_file() {
    let base = tempdir().unwrap();
    let root = base.path().canonicalize().unwrap();
    assert!(directory(&root.join("..")).is_err());
    let parent = directory(&root).unwrap();
    let src = root.join("movie.mp4");
    fs::write(&src, b"film").unwrap();
    let original = src.metadata().unwrap();
    fs::rename(&src, root.join("saved")).unwrap();
    fs::create_dir(&src).unwrap();
    fs::write(src.join("child"), b"preserve").unwrap();
    assert!(
        relocate(
            &parent,
            OsStr::new("movie.mp4"),
            &parent,
            OsStr::new("stage"),
            &original
        )
        .is_err()
    );
    assert_eq!(fs::read(src.join("child")).unwrap(), b"preserve");
    assert!(!root.join("stage").exists());
    assert_eq!(fs::read(root.join("saved")).unwrap(), b"film");
}

#[test]
fn checks_playback_between_hash_chunks_and_rejects_short_reads() {
    let bytes = vec![42; 4 * 1024 * 1024 + 1];
    let mut checks = 0;
    let digest = hash_contents(&bytes[..], bytes.len() as u64, || checks += 1).unwrap();
    assert_eq!(digest, blake3::hash(&bytes));
    assert_eq!(checks, 9);
    assert!(hash_contents(&bytes[..1], 2, || {}).is_err());
    assert_eq!(
        hash_contents(&[][..], 0, || panic!()).unwrap(),
        blake3::hash(&[])
    );
}

#[test]
fn preserves_ebml_evidence_when_decoding_aborts() {
    let line = "[in#0 @ 0x0] [error] 0x00 at pos 4 (0x4) invalid as first byte of an EBML number";
    let mut found = Vec::new();
    assert!(!record_ebml(
        &line.replace("[error]", "[info]"),
        0.,
        &mut found
    ));
    assert!(!record_ebml(
        "[error] unexpected end at pos 4",
        0.,
        &mut found
    ));
    assert!(record_ebml(line, -0.1, &mut found));
    assert!(record_ebml(line, 0.5, &mut found));
    let damage = json!({"kind":"EBML 封装异常","at":0.0,"byteOffset":4});
    assert_eq!(found, vec![damage.clone()]);
    found.push(json!({"kind":"解码异常","at":0.0}));
    assert_eq!(outcome(true, found.clone()), ("done", json!(found)));
    assert_eq!(outcome(false, found), ("failed", json!([damage])));
    assert_eq!(outcome(false, vec![]), ("failed", json!([])));
}

#[test]
fn templates_respect_metadata_boundaries_and_preserve_legacy_names() {
    let mut item = Item {
        subscription: Default::default(),
        preserve_stem: false,
        scope_conflict: false,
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
        destination(&item, dir, false).unwrap(),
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
        assert_eq!(destination(&item, dir, false).unwrap(), dir.join(expected));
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
    assert!(destination(&item, dir, false).is_err());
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
    let stamp = format!("{}:0", media::version(&path.metadata().unwrap()));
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

#[test]
fn private_import_keeps_filename_and_groups_under_stem() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("[A] Example.1080p.mp4"), b"sample").unwrap();
    let mut item = film(dir.path(), "[A] Example.1080p.mp4");
    item.title = "[A] Example.1080p".into();
    item.naming = "{title}/{title}{clean}".into();
    item.episode.clear();
    assert_eq!(
        destination(&item, dir.path(), false).unwrap(),
        dir.path().join("[A] Example.1080p/[A] Example.1080p")
    );
}

#[test]
fn flat_preserves_specials_source_versions_and_audio() {
    in_library(|root| {
        fs::create_dir(root.join("Show [tmdbid=73]")).unwrap();
        let name = "Show [tmdbid=73]/Source.1080p.mkv";
        fs::write(root.join(name), "video").unwrap();
        fs::write(root.join(name).with_extension("ja.m4a"), "audio").unwrap();
        let mut item = film(root, name);
        item.naming = "{flat}{title}".into();
        item.season = "0".into();
        item.episode = "2".into();
        item.id = "12345678-0000-0000-0000-000000000001".into();
        let expected = "Lake (2025) [tmdbid=73].S00E02.1080p";
        assert_eq!(
            destination(&item, root, false).unwrap(),
            root.join(expected)
        );
        fs::write(root.join(format!("{expected}.mkv")), "other").unwrap();
        let files = plan(vec![item], Action::Move, 0).unwrap();
        assert_eq!(files.len(), 2);
        for (f, suffix) in files.iter().zip(["ja.m4a", "mkv"]) {
            assert_eq!(
                f.target.as_ref().unwrap(),
                &root.join(format!("{expected}.12345678.{suffix}"))
            );
        }
        for bad in [
            "{flat}../{title}",
            "{flat}{title}/{season}",
            "{title}{flat}",
        ] {
            assert!(validate_template(bad).is_err());
        }
    });
}

#[test]
fn intake_moves_full_language_tracks_without_expanding_source_deletion() {
    in_library(|root| {
        let incoming = root.join("Lake (2025)");
        let subs = incoming.join("Subs");
        fs::create_dir_all(&subs).unwrap();
        let video = "Lake (2025)/Lake (2025).mp4";
        fs::write(root.join(video), "video").unwrap();
        let movie = || {
            let mut item = film(root, video);
            item.episode.clear();
            item.season.clear();
            item.naming = "{flat}{title}".into();
            item
        };
        let tracks = [
            "full.eng", "full.fre", "full.ger", "full.ita", "full.spa", "it",
        ];
        for tag in tracks
            .into_iter()
            .chain(["full", "full.notes", "extra.ita", "full.ita.bak"])
        {
            fs::write(subs.join(format!("Lake (2025).{tag}.srt")), "text").unwrap();
        }
        let targets: HashSet<_> = intake(vec![movie()], 0)
            .unwrap()
            .into_iter()
            .map(|f| f.target.unwrap())
            .collect();
        assert_eq!(targets.len(), tracks.len() + 1);
        assert!(targets.contains(&root.join("Lake.mp4")));
        for tag in tracks {
            assert!(targets.contains(&root.join(format!("Lake.{tag}.srt"))));
        }
        let deleted = plan(vec![movie()], Action::Delete, 0).unwrap();
        assert_eq!(deleted.len(), 1);
        assert_eq!(deleted[0].path, root.join(video));
        fs::write(incoming.join("Lake (2025).full.mkv"), "another cut").unwrap();
        let moved = intake(vec![movie()], 0).unwrap();
        assert_eq!(moved.len(), 2);
        assert!(
            moved
                .iter()
                .all(|f| !f.path.to_string_lossy().contains(".full."))
        );
    });
}

#[test]
fn intake_keeps_romanian_subtitles_with_the_movie_for_archiving() {
    in_library(|root| {
        fs::write(root.join(".media-subscriptions-root"), "").unwrap();
        let video = "片名 (2010)/片名 (2010).mp4";
        let subs = root.join("片名 (2010)/Subs");
        fs::create_dir_all(&subs).unwrap();
        fs::write(root.join(video), "video").unwrap();
        let original = "1\n00:00:01,000 --> 00:00:03,000\nBună dimineața!\n";
        let source = subs.join("片名 (2010).rum.srt");
        let unknown = subs.join("片名 (2010).notes.rum.srt");
        fs::write(&source, original).unwrap();
        fs::write(&unknown, "unrelated").unwrap();
        let movie = || {
            let mut item = film(root, video);
            item.title = "片名".into();
            item.year = "2010".into();
            item.episode.clear();
            item.season.clear();
            item
        };
        let delete = preview(movie(), Action::Delete);
        assert_eq!(delete.files.len(), 1);
        assert_eq!(delete.files[0].path, root.join(video));
        let batch = Plan {
            subscriptions: vec![],
            action: Action::Move,
            roots: movie().roots,
            files: intake(vec![movie()], 0).unwrap(),
        };
        check_plan(&batch, &[]).unwrap();
        for file in &batch.files {
            apply(&batch, file, &[], ".mymedia-move", None).unwrap();
        }
        assert_eq!(fs::read(root.join("片名.mp4")).unwrap(), b"video");
        assert_eq!(fs::read_to_string(unknown).unwrap(), "unrelated");
        assert!(!source.exists());
        let sidecar = root.join("片名.rum.srt");
        assert_eq!(fs::read_to_string(&sidecar).unwrap(), original);
        let video = media::files::File {
            path: root.join("片名.mp4").to_str().unwrap().into(),
            bytes: 5,
            version: String::new(),
        };
        let mut imports = vec![];
        let inventory = media::captions::index(
            std::slice::from_ref(&video),
            vec![sidecar.clone()],
            &mut imports,
            "zh-CN",
            true,
        );
        assert!(!inventory[&video.path].target);
        assert!(inventory[&video.path].pending.is_empty());
        assert_eq!(imports, [(video.path, sidecar, "rum.srt".into())]);
    });
}

#[test]
fn intake_keeps_database_hints_out_of_destinations() {
    in_library(|root| {
        fs::create_dir(root.join("Lake [tmdbid=73]")).unwrap();
        let name = "Lake [tmdbid=73]/[Group] Lake.1080p.mkv";
        fs::write(root.join(name), "video").unwrap();
        let files = intake(vec![film(root, name)], 0).unwrap();
        assert_eq!(
            files[0].target.as_ref().unwrap(),
            &root.join("Lake/Season 01/[Group] Lake.1080p.mkv")
        );
        let mut movie = film(root, name);
        movie.episode.clear();
        movie.season.clear();
        movie.naming = "{flat}{title}".into();
        assert_eq!(destination(&movie, root, false).unwrap(), root.join("Lake"));
        movie.naming = "{flat}{title} ({year})".into();
        assert_eq!(
            destination(&movie, root, false).unwrap(),
            root.join("Lake (2025)")
        );
        let files = intake(vec![movie], 0).unwrap();
        assert_eq!(files[0].target.as_ref().unwrap(), &root.join("Lake.mkv"));
    });
}

#[test]
fn reuse_unique_season_folder_and_reject_remakes_without_year() {
    in_library(|root| {
        fs::create_dir_all(root.join("Lake (2025)/Season 1")).unwrap();
        fs::write(root.join("Lake.1x02.mkv"), "video").unwrap();
        let mut item = film(root, "Lake.1x02.mkv");
        item.year.clear();
        let files = intake(vec![item], 0).unwrap();
        assert_eq!(
            files[0].target.as_ref().unwrap(),
            &root.join("Lake (2025)/Season 1/Lake.1x02.mkv")
        );
        fs::create_dir_all(root.join("Lake (2005)")).unwrap();
        let mut item = film(root, "Lake.1x02.mkv");
        item.year.clear();
        assert!(intake(vec![item], 0).is_err());
    });
}

#[test]
fn intake_preserves_delivered_season_with_provider_hint_and_fullwidth_title() {
    in_library(|root| {
        let folder = "湖！ (2025) [tmdbid=73]/Season 1";
        fs::create_dir_all(root.join(folder)).unwrap();
        let name = format!("{folder}/湖！ S01E02.mkv");
        fs::write(root.join(&name), "video").unwrap();
        for year in ["", "2025"] {
            let mut item = film(root, &name);
            item.title = "湖!".into();
            item.year = year.into();
            assert_eq!(
                intake(vec![item], 0).err().unwrap().message.as_deref(),
                Some("没有需要变更的文件")
            );
        }
        let mut item = film(root, &name);
        item.title = "湖!".into();
        item.season = "02".into();
        let files = intake(vec![item], 0).unwrap();
        assert!(
            files[0]
                .target
                .as_ref()
                .unwrap()
                .ends_with("Season 02/湖！ S01E02.mkv")
        );
    });
}
