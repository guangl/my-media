use super::{
    AMBIGUOUS, CONFLICT, IO, Prepared, Work, anime_files, candidate, checked, directory, feature,
    files, filter_extras, filter_sample, guard, identity, inspect, install, inventory, mark_movie,
    mount, organized_movie, prepare_archive, probe, rollback, root, stream_duration,
    validate_sample, verify_install,
};
use crate::{Acquisition, playback::tests::tool, s, support::with_env};
use media_organizer_core::disk::delivery::{publish, replace, stage, verify_copy};
use rustix::fs::{XattrFlags, setxattr};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    os::unix::{
        fs::{PermissionsExt, symlink},
        net::UnixListener,
    },
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};
use tempfile::TempDir;

fn write(path: &Path, size: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    File::create(path).unwrap().set_len(size).unwrap();
}

fn sandbox(body: impl FnOnce(&Path)) {
    let temp = TempDir::new().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let paths = [
        ("STAGE", "stage"),
        ("LIBRARY", "anime"),
        ("SERIES_LIBRARY", "series"),
        ("MOVIE_LIBRARY", "movie"),
        ("AV_LIBRARY", ".private-video"),
    ]
    .map(|(key, name)| {
        let dir = base.join(name);
        write(&dir.join(".media-subscriptions-root"), 1);
        (key, dir)
    });
    let mut vars: Vec<_> = paths
        .iter()
        .map(|(key, p)| (*key, p.to_str().unwrap()))
        .collect();
    vars.extend([
        ("TEST_MEDIA_PATH", base.to_str().unwrap()),
        ("MIN_GIB", "0"),
    ]);
    with_env(&vars, || body(&base));
}
#[test]
fn root_rejects_unmarked_nested_aliased_or_private_paths() {
    assert_eq!(mount("STAGE"), Path::new("downloads"));
    assert_eq!(mount("LIBRARY"), Path::new("library"));
    assert!(root("other").is_err());
    assert!(root("movie").is_err());
    with_env(&[("MOVIE_LIBRARY", "relative")], || {
        assert!(root("movie").is_err())
    });
    sandbox(|base| {
        guard("movie").unwrap();
        with_env(&[("MIN_GIB", "999999999")], || {
            assert_eq!(guard("movie"), Err("磁盘空间不足"))
        });
        let dir = base.join("library");
        let test = |key: &str, name: &str, path: &Path| {
            with_env(&[(key, path.to_str().unwrap())], || root(name))
        };
        assert!(test("LIBRARY", "anime", &dir).is_err());
        fs::create_dir(&dir).unwrap();
        assert!(test("LIBRARY", "anime", &dir).is_err());
        let marker = "user.media-subscriptions-root";
        setxattr(&dir, marker, b"0", XattrFlags::empty()).unwrap();
        assert!(test("LIBRARY", "anime", &dir).is_err());
        setxattr(&dir, marker, b"1", XattrFlags::empty()).unwrap();
        assert_eq!(test("LIBRARY", "anime", &dir).unwrap(), dir);
        let alias = base.join("alias");
        symlink(&dir, &alias).unwrap();
        assert!(test("LIBRARY", "anime", &alias).is_err());
        assert!(test("AV_LIBRARY", "av", &dir).is_err());
        assert!(test("LIBRARY", "anime", &base.join(".private-video")).is_err());
        assert!(test("LIBRARY", "anime", &base.join("stage")).is_err());
        write(&base.join(".media-subscriptions-root"), 1);
        assert!(test("LIBRARY", "anime", base).is_err());
        with_env(&[("STAGE", "/dev")], || {
            assert_eq!(root("anime").unwrap(), base.join("anime"))
        });
        let child = base.join("stage/child");
        write(&child.join(".media-subscriptions-root"), 1);
        assert!(test("LIBRARY", "anime", &child).is_err());
    })
}
#[test]
fn scans_reject_symlinks_and_limit_depth_and_file_count() {
    sandbox(|base| {
        let dir = base.join("stage");
        let mut out = vec![];
        assert_eq!(files(&dir.join("missing"), 0, false, &mut out), Err(IO));
        write(&dir.join("deep/.hidden"), 1);
        write(&dir.join("deep/empty.mkv"), 0);
        assert!(identity(&dir.join("deep/empty.mkv")).is_err());
        assert!(identity(&dir.join("deep")).is_err());
        assert!(checked(&dir.join("deep/empty.mkv/child")).is_err());
        files(&dir, 0, false, &mut out).unwrap();
        assert!(out.is_empty());
        files(&dir, 1, true, &mut out).unwrap();
        assert!(files(&dir, 0, true, &mut vec![]).is_err());
        let socket = dir.join("socket");
        let listener = UnixListener::bind(&socket).unwrap();
        assert!(files(&dir, 1, true, &mut vec![]).is_err());
        drop(listener);
        fs::remove_file(socket).unwrap();
        assert_eq!(out.len(), 3);
        let mut full = vec![PathBuf::new(); 100000];
        assert_eq!(
            files(&dir.join("deep"), 0, true, &mut full),
            Err("目录文件过多")
        );
        symlink(dir.join("deep"), dir.join("alias")).unwrap();
        assert_eq!(files(&dir, 1, true, &mut out), Err("拒绝符号链接"));
        assert!(checked(&dir.join("alias")).is_err());
        assert!(identity(&dir.join("alias/.hidden")).is_err());
    })
}
#[test]
fn directories_support_padded_and_legacy_seasons_but_block_traversal() {
    sandbox(|base| {
        for name in [".hidden", "a/b", ""] {
            let show = json!({"kind":"anime","title":name});
            assert!(directory(&show).is_err());
        }
        let mut show = json!({"kind":"anime","title":"Title","season":2,"automatic":true,"bgm":12});
        let old = base.join("anime/Title/Season 2");
        let new = base.join("anime/Title/Season 02");
        assert_eq!(directory(&show).unwrap(), new);
        show["automatic"] = json!(false);
        assert_eq!(directory(&show).unwrap(), new);
        fs::create_dir_all(&old).unwrap();
        assert_eq!(directory(&show).unwrap(), old);
        fs::create_dir_all(&new).unwrap();
        assert!(directory(&show).is_err());
    })
}
#[test]
fn single_special_verifies_the_file_and_counts_only_its_own_slot() {
    sandbox(|base| {
        let show = json!({"kind":"anime","title":"Show (1996) [tmdbid=30983]",
            "season":0,"start":35,"end":35,"total":1,"bgm":42,
            "feeds":[{"url":"https://anibt.net/rss/anime.xml?bgmId=42","offset":0}]});
        let folder = directory(&show).unwrap();
        assert_eq!(folder, base.join("anime/Show/Season 00"));
        write(&folder.join("Show S00E01.mkv"), 1);
        assert!(inventory(&show).unwrap().is_empty());
        write(&folder.join("Show S00E35.mkv"), 1);
        assert_eq!(inventory(&show).unwrap(), BTreeSet::from([35]));
        for (tag, name, ok) in [
            ("a", "Show S01E01", false),
            ("b", "Show S00E01", false),
            ("c", "Show S00E35", true),
            ("d", "Show 特别篇 30号杀人事件", true),
        ] {
            let job = json!({"tag":tag,"n":35,"ep":35});
            write(&base.join(format!("stage/{tag}/{name}.mkv")), 1);
            assert_eq!(candidate(&show, &job).is_ok(), ok);
        }
    });
}

#[test]
fn anime_inventory_checks_episode_year_marker_and_inode_across_aliases() {
    sandbox(|base| {
        let show = json!({"kind":"anime","title":"Show (2023) [tmdbid=123]","season":1,"bgm":42});
        let folder = directory(&show).unwrap();
        let alternate = base.join("anime/Show/Season 1");
        for file in [
            "Show S01E01 [tmdbid=123]",
            "Show S01E11 [tmdbid=456]",
            "Show S01E02 [bangumiid=42]",
            "Show S01E12 [bangumiid=23]",
            "Show (2023) S01E03",
            "Show (2024) S01E13",
            "Show S02E14",
            "Show S01E00",
            "invalid",
            "Other S01E04",
            "release S01E05 HD",
        ] {
            write(&folder.join(format!("{file}.mkv")), 1);
        }
        for file in ["Show (2023) S01E06", "Other S01E07", "release S01E08 HD"] {
            write(&alternate.join(format!("{file}.mkv")), 1);
        }
        write(&folder.join("Show S01E15.mkv"), 0);
        write(&folder.join("Show S01E16.txt"), 1);
        fs::hard_link(
            folder.join("Other S01E04.mkv"),
            folder.join("Copy S01E04.mkv"),
        )
        .unwrap();
        assert_eq!(anime_files(&folder, &show).unwrap().len(), 6);
        assert_eq!(
            inventory(&show).unwrap(),
            BTreeSet::from([1, 2, 3, 4, 5, 6])
        );
        let plain = json!({"kind":"anime","title":"Show","season":1});
        assert!(!inventory(&plain).unwrap().contains(&2));
        assert!(inventory(&plain).unwrap().contains(&13));
        let alias = base.join("anime/Title/Season 1");
        fs::create_dir_all(alias.parent().unwrap()).unwrap();
        symlink(&folder, &alias).unwrap();
        for title in ["Title", ".invalid", "bad/name", " spaces "] {
            let other = json!({"title":title,"season":1});
            assert!(anime_files(&alias, &other).unwrap().is_empty());
        }
    });
}
#[test]
fn other_libraries_scan_title_variants_and_reject_unrelated_entries() {
    sandbox(|base| {
        let av = json!({"kind":"av","title":"ABC-123"});
        let folder = base.join(".private-video");
        write(&folder.join("nested/ABC-123.mp4"), 1);
        write(&folder.join("unrelated.mp4"), 1);
        symlink(folder.join("nested"), folder.join("link")).unwrap();
        assert_eq!(inventory(&av).unwrap(), BTreeSet::from([1]));
        let series = json!({"kind":"series","title":"Ocean","season":1,"ref":"tmdb:123"});
        write(&base.join("series/Ocean (2019)/Ocean S01E02.mkv"), 1);
        write(&base.join("series/Other/Ocean S01E03.mkv"), 1);
        write(&base.join("series/Ocean/Ocean S01E04.mkv"), 1);
        let have = inventory(&series).unwrap();
        assert!(have.contains(&4));
        assert!(!have.contains(&3));
        let movie = json!({"kind":"movie","title":"Ocean","year":2025,"ref":"tmdb:123"});
        write(&base.join("movie/Other/Ocean.2025.mkv"), 1);
        write(&base.join("movie/Ocean (2019)/Ocean.2019.mkv"), 1);
        assert!(inventory(&movie).unwrap().is_empty());
        write(&base.join("movie/Ocean (2025)/Ocean.2025.mkv"), 1);
        assert_eq!(inventory(&movie).unwrap(), BTreeSet::from([1]));
    })
}

fn metadata(height: i64, duration: &str) -> Value {
    json!({"format":{"duration":duration},"streams":[{"codec_type":"video","width":1920,"height":height,"pix_fmt":"yuv420p10le"},{"codec_type":"audio","codec_name":"aac"}]})
}
fn prober(base: &Path, data: &Value) {
    tool(base, "ffprobe", &format!("echo '{data}'"));
}
#[test]
fn probe_validates_source_streams_duration_and_color_metadata() {
    sandbox(|base| {
        let src = base.join("clip.mkv");
        write(&src, 1000);
        tool(
            base,
            "ffprobe",
            r#"for last do :; done; echo changed >> "$last""#,
        );
        assert_eq!(probe(&src), Err("视频检测失败"));
        tool(base, "ffprobe", "echo bad");
        assert!(probe(&src).is_err());
        let mut multi = metadata(1080, "10");
        multi["streams"][1]["codec_type"] = json!("video");
        prober(base, &multi);
        assert_eq!(probe(&src), Err("视频包含多个画面轨道，请人工确认"));
        for duration in ["unknown", "NaN", "0"] {
            prober(base, &metadata(1080, duration));
            assert!(probe(&src).is_err());
        }
        for (i, k, val) in [
            (0, "height", json!(0)),
            (0, "width", json!(0)),
            (0, "codec_type", json!("data")),
            (1, "codec_name", Value::Null),
        ] {
            let mut data = metadata(1080, "60");
            data["streams"][i][k] = val;
            prober(base, &data);
            assert!(probe(&src).is_err());
            if i == 1 {
                assert!(inspect(&src, false).is_ok());
            }
        }
        for (color, label) in [
            ("smpte2084", "HDR PQ"),
            ("arib-std-b67", "HLG"),
            ("bt709", "SDR"),
        ] {
            let mut data = metadata(1080, "3600");
            data["streams"][0]["color_transfer"] = json!(color);
            data["streams"]
                .as_array_mut()
                .unwrap()
                .push(json!({"codec_type":"subtitle","tags":{"language":"zho"}}));
            data["streams"]
                .as_array_mut()
                .unwrap()
                .push(json!({"codec_type":"video","disposition":{"attached_pic":1}}));
            prober(base, &data);
            let spec = probe(&src).unwrap();
            assert_eq!(spec["color"], label);
            assert_eq!(spec["depth"], "10 bit");
            assert_eq!(spec["chinese"], true);
            assert_eq!(spec["subtitles"], "zho");
        }
    })
}

#[test]
fn samples_must_match_the_main_name_location_extension_and_size() {
    sandbox(|base| {
        let main = base.join("Film.mkv");
        let clip = base.join("Sample/Film.sample.mkv");
        let sub = base.join("Film.zh.srt");
        write(&main, 1000);
        write(&clip, 50);
        let mut paths = vec![
            main.clone(),
            clip.clone(),
            sub.clone(),
            base.join("Film.sample.srt"),
        ];
        filter_sample(base, &mut paths).unwrap();
        assert_eq!(paths, [main.clone(), sub]);
        for mut invalid in [vec![], vec![main.clone(), clip.clone(), clip.clone()]] {
            assert_eq!(filter_sample(base, &mut invalid), Err(AMBIGUOUS));
        }
        for (name, size) in [
            ("Other/Sample/Film.sample.mkv", 50),
            ("Sample/Film.sample.avi", 50),
            ("Sample/Film.mkv", 50),
            ("Sample/Other.sample.mkv", 50),
            ("Sample/Film.sample.mkv", 51),
            ("Sample/Film.sample.mkv", (64 << 20) + 1),
        ] {
            let file = base.join(name);
            write(&file, size);
            assert_eq!(
                filter_sample(base, &mut vec![main.clone(), file]),
                Err(AMBIGUOUS)
            );
        }
    })
}

fn feature_and_extras(base: &Path, main: u64, clip: u64) {
    let main = metadata(1080, &main.to_string());
    let clip = metadata(720, &clip.to_string());
    tool(
        base,
        "ffprobe",
        &format!(
            r#"for last do :; done
case "$last" in
  */ABC-123.mp4) echo '{main}' ;;
  *) echo '{clip}' ;;
esac"#
        ),
    );
}

#[test]
fn extras_are_filtered_only_for_a_verified_feature_with_short_promos() {
    sandbox(|base| {
        let av = json!({"kind":"av","title":"ABC-123"});
        let folder = base.join("ABC-123");
        let main = folder.join("ABC-123.mp4");
        let promo = folder.join("promo.mp4");
        let trailer = folder.join("trailer.mp4");
        let sub = folder.join("ABC-123.srt");
        let lang = folder.join("Subs/ABC-123.chs.ass");
        write(&main, 512 << 20);
        write(&promo, 400);
        write(&trailer, 400);
        feature_and_extras(base, 2400, 30);
        let mut paths = vec![
            main.clone(),
            promo.clone(),
            sub.clone(),
            lang.clone(),
            folder.join("ABC-1234.srt"),
            folder.join("Extras/ABC-123.srt"),
            folder.join("ABC-123.trailer.srt"),
        ];
        filter_extras(&av, base, &mut paths).unwrap();
        assert_eq!(paths, [main.clone(), sub, lang]);
        let mut multiple = vec![main.clone(), promo.clone(), trailer.clone()];
        filter_extras(&av, base, &mut multiple).unwrap();
        assert_eq!(multiple, std::slice::from_ref(&main));
        let reject = |mut paths| {
            assert_eq!(
                filter_extras(&av, base, &mut paths),
                Err(AMBIGUOUS),
                "{paths:?}"
            )
        };
        reject(vec![promo.clone(), trailer.clone()]);
        let mut many = vec![promo.clone(); 5];
        many.insert(0, main.clone());
        reject(many);
        for name in ["ABC-123/ABC-123.avi", "ABC-123.mp4", "Other/ABC-123.mp4"] {
            let path = base.join(name);
            write(&path, 512 << 20);
            reject(vec![path, promo.clone()]);
        }
        write(&main, 1);
        reject(vec![main.clone(), promo.clone()]);
        write(&main, 512 << 20);
        feature_and_extras(base, 2399, 30);
        reject(vec![main.clone(), promo.clone()]);
        feature_and_extras(base, 2400, 30);
        for (name, size) in [
            ("promo.mp4", 1),
            ("ABC-123/promo.mkv", 1),
            ("ABC-123/part 2.mp4", 1),
            ("ABC-123/intro.mp4", 5 << 20),
            ("ABC-123/intro.mp4", 1 << 20),
        ] {
            let path = base.join(name);
            write(&path, size);
            reject(vec![main.clone(), path]);
        }
        let intro = folder.join("intro.mp4");
        write(&intro, 1);
        reject(vec![main.clone(), intro, trailer.clone()]);
        feature_and_extras(base, 2400, 91);
        reject(vec![main.clone(), promo.clone(), trailer.clone()]);
        reject(vec![main.clone(), promo.clone()]);
        feature_and_extras(base, 2400, 31);
        write(&promo, 3 << 20);
        write(&trailer, 3 << 20);
        reject(vec![main, promo, trailer]);
    })
}

#[test]
fn candidate_rejects_invalid_tags_ambiguous_downloads_and_episode_mismatches() {
    sandbox(|base| {
        let av = json!({"kind":"av","title":"ABC-123"});
        let anime = json!({"kind":"anime","season":1});
        let job = json!({"tag":"tag","n":3,"ep":5});
        assert!(candidate(&av, &json!({"tag":"../"})).is_err());
        assert!(candidate(&av, &job).is_err());
        let dir = base.join("stage/tag");
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(candidate(&av, &job), Err(AMBIGUOUS));
        assert_eq!(candidate(&json!({}), &job), Err(AMBIGUOUS));
        let wrong = dir.join("DEF-123.mp4");
        write(&wrong, 1);
        assert!(candidate(&av, &job).is_err());
        fs::remove_file(wrong).unwrap();
        for (name, ok) in [
            ("S01E03", true),
            ("S01E05", true),
            ("S01E06", false),
            ("S02E03", false),
        ] {
            let path = dir.join(format!("Show {name}.mkv"));
            write(&path, 1);
            assert_eq!(candidate(&anime, &job).is_ok(), ok);
            fs::remove_file(path).unwrap();
        }
        let disc = dir.join("video.iso");
        write(&disc, 1);
        let dvd = json!({"tag":"tag","_disc":true});
        assert_eq!(candidate(&anime, &dvd).unwrap().0, disc);
        assert!(candidate(&anime, &job).is_err());
    })
}

#[test]
fn archive_workers_wait_for_active_jobs_drop_stale_results_and_handle_disconnect() {
    let temp = TempDir::new().unwrap();
    let (service, wake) = Acquisition::open(
        temp.path().join("state.json"),
        "test-secret-0123456".into(),
        true,
        false,
    )
    .unwrap();
    let show = json!({"kind":"series"});
    let job = json!({"tag":"bad/"});
    let (tx, worker) = mpsc::channel();
    *service.archive.lock().unwrap() = Some(Work {
        binding: json!(["old"]),
        worker,
    });
    Arc::make_mut(&mut *service.state.write().unwrap()).data["jobs"] =
        json!({"old":{"state":"核验文件"}});
    let poll = || prepare_archive(&service, &show, &job);
    assert!(poll().unwrap().is_none());
    Arc::make_mut(&mut *service.state.write().unwrap()).data["jobs"]["old"]["_manual"] =
        json!(true);
    assert!(poll().unwrap().is_none());
    Arc::make_mut(&mut *service.state.write().unwrap()).data["jobs"]["old"]["state"] =
        json!("完成");
    tx.send(Err(IO)).unwrap();
    assert!(poll().unwrap().is_none());
    assert_eq!(
        service.archive.lock().unwrap().as_ref().unwrap().binding[0],
        "bad/"
    );
    wake.recv_timeout(std::time::Duration::from_secs(10))
        .unwrap();
    assert_eq!(poll().err(), Some("下载目录映射错误"));
    let (tx, worker) = mpsc::channel();
    drop(tx);
    *service.archive.lock().unwrap() = Some(Work {
        binding: json!(["bad/", null, null, null, null, show]),
        worker,
    });
    assert_eq!(poll().err(), Some(IO));
}

#[test]
fn replacement_keeps_a_hard_link_to_only_the_previously_verified_target() {
    sandbox(|base| {
        let src = base.join("input");
        let dest = base.join("output");
        let backup = base.join("backup");
        fs::write(&src, "new content").unwrap();
        fs::write(&dest, "old content").unwrap();
        let original = identity(&dest).unwrap();
        assert_eq!(replace(&src, &dest, &Value::Null, &backup), Err(CONFLICT));
        write(&backup, 1);
        assert_eq!(replace(&src, &dest, &original, &backup), Err(CONFLICT));
        fs::remove_file(&backup).unwrap();
        assert_eq!(replace(&src, &dest, &original, &backup), identity(&dest));
        assert_eq!(fs::read(&dest).unwrap(), b"new content");
        assert_eq!(
            fs::metadata(&dest).unwrap().permissions().mode() & 0o777,
            0o644
        );
        assert_eq!(identity(&backup).unwrap(), original);
        assert_eq!(fs::read(&backup).unwrap(), b"old content");
    });
}

#[test]
fn install_rechecks_prepared_file_and_rejects_existing_titles_and_caption_collisions() {
    sandbox(|base| {
        let av = json!({"kind":"av","title":"ABC-123"});
        let job = json!({"tag":"tag","n":1,"score":1});
        let dir = base.join("stage/tag");
        let src = dir.join("ABC-123.mp4");
        write(&src, 400);
        let prepared = |source: PathBuf, original| {
            Some(Prepared {
                source,
                original,
                prepared: None,
            })
        };
        let apply = |ready| install(&av, &job, &Value::Null, ready);
        assert_eq!(apply(prepared(src.clone(), Value::Null)), Err(CONFLICT));
        let outside = base.join("stage/ABC-123.mp4");
        write(&outside, 2);
        assert_eq!(
            apply(prepared(outside.clone(), identity(&outside).unwrap())),
            Err(CONFLICT)
        );
        prober(base, &metadata(1080, "10"));
        write(&dir.join("ABC-123.zh.srt"), 10);
        let duplicate = dir.join("Subs/ABC-123.zh.srt");
        write(&duplicate, 1);
        assert_eq!(apply(None), Err("字幕冲突"));
        fs::remove_file(&duplicate).unwrap();
        let existing = base.join(".private-video/ABC-123.zh.srt");
        write(&existing, 1);
        assert_eq!(apply(None), Err("字幕冲突"));
        fs::remove_file(&existing).unwrap();
        let receipt = apply(None).unwrap();
        assert!(receipt["device"].is_number());
        assert_eq!(fs::metadata(existing).unwrap().len(), 10);
        assert_eq!(apply(None), Err(CONFLICT));
    });
}

#[test]
fn anime_upgrades_and_rollback_require_exact_receipts_and_no_competing_copy() {
    sandbox(|base| {
        let mut show = json!({"kind":"anime","title":"Ocean","season":1,"automatic":true,"bgm":1});
        let mut job = json!({"tag":"tag","n":1,"score":1,"url":"first"});
        let src = base.join("stage/tag/Ocean S01E01.mkv");
        write(&src, 400);
        prober(base, &metadata(720, "3600"));
        assert_eq!(
            install(&show, &job, &Value::Null, None),
            Err("实测视频分辨率不足，已阻止入库")
        );
        prober(base, &metadata(1080, "3600"));
        let old = install(&show, &job, &Value::Null, None).unwrap();
        let dest = Path::new(s(&old["path"]));
        assert_eq!(dest, base.join("anime/Ocean/Season 01/Ocean S01E01.mkv"));
        assert_eq!(old["_organized"], "Ocean/Season 01/Ocean S01E01.mkv");
        assert_eq!(fs::read(&src).unwrap(), fs::read(dest).unwrap());
        assert_eq!(fs::metadata(dest).unwrap().len(), 400);
        write(&src, 600);
        assert_eq!(install(&show, &job, &old, None), Err(CONFLICT));
        show["upgrade"] = json!(true);
        show["locked"] = json!([1]);
        assert_eq!(install(&show, &job, &old, None), Err(CONFLICT));
        show["locked"] = json!([]);
        assert_eq!(install(&show, &job, &old, None), Err(CONFLICT));
        job["score"] = json!(2);
        let duplicate = dest.with_file_name("Other S01E01.mkv");
        write(&duplicate, 1);
        assert_eq!(install(&show, &job, &old, None), Err(CONFLICT));
        fs::remove_file(&duplicate).unwrap();
        for field in ["identity", "path", "device"] {
            let mut wrong = old.clone();
            wrong[field] = Value::Null;
            assert_eq!(install(&show, &job, &wrong, None), Err(CONFLICT));
        }
        let legacy = base.join("anime/Ocean/Season 1");
        fs::create_dir_all(&legacy).unwrap();
        assert!(install(&show, &job, &old, None).is_err());
        fs::remove_dir(legacy).unwrap();
        let larger = metadata(2160, "3600");
        let smaller = metadata(1080, "3600");
        tool(
            base,
            "ffprobe",
            &format!(
                r#"for last do :; done
case "$last" in
  */anime/*) echo '{larger}' ;;
  *) echo '{smaller}' ;;
esac"#
            ),
        );
        assert_eq!(install(&show, &job, &old, None), Err(CONFLICT));
        prober(base, &smaller);
        let occupied = dest.with_file_name(".tag.bak");
        fs::write(&occupied, b"keep").unwrap();
        assert_eq!(install(&show, &job, &old, None), Err(CONFLICT));
        assert_eq!(fs::read(&occupied).unwrap(), b"keep");
        assert_eq!(fs::metadata(dest).unwrap().len(), 400);
        fs::remove_file(occupied).unwrap();
        tool(base, "ffmpeg", "exit 1");
        assert_eq!(install(&show, &job, &old, None), Err(CONFLICT));
        assert_eq!(fs::metadata(dest).unwrap().len(), 400);
        tool(base, "ffmpeg", "printf '%16000s' x");
        let dangling = dest.with_file_name(".tag.bak");
        symlink("missing-file", &dangling).unwrap();
        assert_eq!(install(&show, &job, &old, None), Err(CONFLICT));
        assert!(dangling.is_symlink());
        fs::remove_file(&dangling).unwrap();
        let receipt = install(&show, &job, &old, None).unwrap();
        assert_eq!(fs::metadata(dest).unwrap().len(), 600);
        assert_eq!(fs::metadata(s(&receipt["backup"])).unwrap().len(), 400);
        let mut state = json!({"shows":{"k":show},"history":{"k":{"1":receipt}}});
        assert!(rollback(&mut json!({}), "k", 1).is_err());
        let mut busy = state.clone();
        busy["jobs"] = json!({"j":{"key":"k","n":1}});
        assert!(rollback(&mut busy, "k", 1).is_err());
        for field in ["path", "backup", "identity", "previous"] {
            let mut wrong = state.clone();
            wrong["history"]["k"]["1"][field] = Value::Null;
            assert!(rollback(&mut wrong, "k", 1).is_err());
        }
        rollback(&mut state, "k", 1).unwrap();
        assert_eq!(fs::metadata(dest).unwrap().len(), 400);
        assert_eq!(state["shows"]["k"]["locked"], json!([1]));
        assert_eq!(state["history"]["k"]["1"]["identity"], old["identity"]);
        assert!(!Path::new(s(&receipt["backup"])).exists());
    })
}
#[test]
fn rejects_misplaced_sample_even_if_name_and_size_match() {
    sandbox(|base| {
        let main = base.join("Film.mkv");
        let clip = base.join("Extras/Film.sample.mkv");
        write(&main, 100);
        write(&clip, 1);
        assert_eq!(validate_sample(&main, &clip, "film"), Err(AMBIGUOUS));
    })
}
#[test]
fn copy_and_replacement_revalidate_both_links_before_publication() {
    sandbox(|base| {
        let src = base.join("input");
        let dest = base.join("existing");
        let backup = base.join("backup");
        write(&src, 10);
        let initial = identity(&src).unwrap();
        assert!(verify_copy(&src, initial.clone(), 9).is_err());
        write(&src, 11);
        assert!(verify_copy(&src, initial, 10).is_err());
        write(&dest, 20);
        write(&backup, 21);
        let before = identity(&dest).unwrap();
        let upgrade = || {
            publish(
                stage(&src, &dest).unwrap(),
                &dest,
                vec![],
                Some((&backup, &before)),
            )
        };
        assert_eq!(upgrade(), Err(CONFLICT));
        fs::rename(&dest, &backup).unwrap();
        write(&dest, 22);
        assert_eq!(upgrade(), Err(CONFLICT));
        assert_eq!(fs::metadata(dest).unwrap().len(), 22);
        assert_eq!(identity(&backup).unwrap(), before);
    })
}

#[test]
fn prepared_media_requires_stable_inputs_folder_and_inventory_after_staging() {
    sandbox(|base| {
        let show = json!({"kind":"anime","season":1,"title":"Ocean"});
        let folder = directory(&show).unwrap();
        let src = base.join("stage/tag/remux.mkv");
        let original = base.join("stage/tag/file.avi");
        write(&src, 11);
        write(&original, 22);
        let check = |folder: &Path, src_id: &Value, original_id: &Value| {
            verify_install(
                &show,
                folder,
                (&src, src_id),
                (&original, original_id),
                1,
                false,
            )
        };
        let src_id = identity(&src).unwrap();
        let original_id = identity(&original).unwrap();
        check(&folder, &src_id, &original_id).unwrap();
        assert_eq!(check(base, &src_id, &original_id), Err(CONFLICT));
        write(&src, 12);
        assert_eq!(check(&folder, &src_id, &original_id), Err(CONFLICT));
        let src_id = identity(&src).unwrap();
        write(&original, 23);
        assert_eq!(check(&folder, &src_id, &original_id), Err(CONFLICT));
        let original_id = identity(&original).unwrap();
        let dest = folder.join("Ocean S01E01.mkv");
        write(&dest, 9);
        assert_eq!(check(&folder, &src_id, &original_id), Err(CONFLICT));
        // An empty destination is invisible to inventory but still blocks publication.
        write(&dest, 0);
        prober(base, &metadata(720, "60"));
        let job = json!({"n":1,"tag":"tag"});
        let prepared = Some(Prepared {
            source: original,
            original: original_id,
            prepared: Some((TempDir::new().unwrap(), src)),
        });
        assert_eq!(install(&show, &job, &Value::Null, prepared), Err(CONFLICT));
    });
}

#[test]
fn xunlei_jobs_only_publish_from_their_own_marked_download_root() {
    let tag = "af-0123456789abcdef0123456789abcdef";
    let show = json!({"kind":"series","title":"Ocean","season":1,"ref":"tmdb:123"});
    let job = json!({"kind":"series","tag":tag,"n":1,"_xl":{"dest":"folder","id":"123"}});
    let plain = json!({"kind":"series","tag":tag,"n":1});
    sandbox(|base| {
        let standard = base.join("stage").join(tag).join("Ocean S01E01.mkv");
        write(&standard, 20);
        let xl = base.join("xl-stage");
        let source = xl.join(tag).join("Ocean S01E01.mkv");
        with_env(&[("XUNLEI_STAGE", xl.to_str().unwrap())], || {
            fs::create_dir(&xl).unwrap();
            assert_eq!(candidate(&show, &job), Err("挂载标记缺失或目录无效"));
            write(&xl.join(".media-subscriptions-root"), 1);
            assert_eq!(candidate(&show, &job), Err("下载目录尚未同步"));
            write(&source, 30);
            assert_eq!(candidate(&show, &job).unwrap().0, source);
            assert_eq!(candidate(&show, &plain).unwrap().0, standard);
            prober(base, &metadata(1080, "3600"));
            let receipt = install(&show, &job, &Value::Null, None).unwrap();
            assert_eq!(fs::metadata(s(&receipt["path"])).unwrap().len(), 30);
            assert_eq!(fs::metadata(standard).unwrap().len(), 20);
        });
    });
}

#[test]
fn xunlei_stage_cannot_overlap_another_mount_in_either_direction() {
    sandbox(|base| {
        let nested = base.join("stage/xl");
        write(&nested.join(".media-subscriptions-root"), 1);
        write(&base.join(".media-subscriptions-root"), 1);
        for (alias, kind) in [
            (base.join("anime"), "anime"),
            (nested, "stage"),
            (base.to_owned(), "series"),
        ] {
            with_env(&[("XUNLEI_STAGE", alias.to_str().unwrap())], || {
                for key in [kind, "xunlei"] {
                    assert_eq!(root(key), Err("下载目录和媒体库必须相互独立"));
                }
            });
        }
    });
}

#[test]
fn flat_movies_require_a_matching_delivery_stamp_and_unchanged_file() {
    sandbox(|base| {
        let show = json!({"kind":"movie","title":"Ocean！特别篇 BONUS STAGE","year":2025,"ref":"tmdb:123"});
        let path = base.join("movie/Ocean!特别篇 BONUS STAGE.mkv");
        write(&path, 500);
        assert!(inventory(&show).unwrap().is_empty());
        let file = File::options().write(true).open(&path).unwrap();
        for invalid in [
            json!({"kind":"series","ref":"tmdb:123"}),
            json!({"kind":"movie","ref":"tmdb:0"}),
        ] {
            mark_movie(&invalid, &file);
        }
        assert!(!organized_movie(&json!({"kind":"series"}), &path, "Ocean"));
        assert!(!organized_movie(&show, &path, "Other"));
        mark_movie(&show, &file);
        assert_eq!(inventory(&show).unwrap(), BTreeSet::from([1]));
        let mut other = show.clone();
        other["ref"] = json!("tmdb:124");
        assert!(inventory(&other).unwrap().is_empty());
        file.set_len(501).unwrap();
        assert!(inventory(&show).unwrap().is_empty());
    });
}

fn feature_probe(base: &Path, seconds: u64, clip_seconds: u64) {
    let main = metadata(1080, &seconds.to_string());
    let clip = metadata(720, &clip_seconds.to_string());
    tool(
        base,
        "ffprobe",
        &format!(
            r#"for last do :; done
case "$last" in
    */Ocean.2024.mkv|*/Show.S01E02.mkv|*/Film.mkv|*/Gekijouban*.mkv) echo '{main}' ;;
    *) echo '{clip}' ;;
esac"#
        ),
    );
}

#[test]
fn feature_selection_excludes_public_bonus_clips_and_only_their_subtitles() {
    sandbox(|base| {
        let folder = base.join("stage/job");
        let film = json!({"kind":"movie","title":"Ocean","year":2024});
        let job = json!({"tag":"job","n":1});
        let movie = folder.join("Ocean.2024.mkv");
        let sub = folder.join("Subs/Ocean.2024.chs.ass");
        write(&movie, 10000);
        write(&sub, 10);
        for path in [
            "Extra/Movie manner.mkv",
            "Extra/PV/PV01.mkv",
            "Extras/Clip.srt",
            "Ocean.2024.花絮.mp4",
            "Subs/Ocean.2024.花絮.zh.ass",
            "Ocean.2024-trailer.mp4",
            "Sample/Ocean.2024.sample.mkv",
        ] {
            write(&folder.join(path), 50);
        }
        feature_probe(base, 5906, 151);
        let (path, mut paths) = candidate(&film, &job).unwrap();
        paths.sort();
        assert_eq!(path, movie);
        assert_eq!(paths, [movie.clone(), sub.clone()]);
        let mut selected = json!({"tag":"job","n":1,"_wanted":[["Ocean.2024.mkv",10000],["Subs/Ocean.2024.chs.ass",10]]});
        let partial = folder.join("Other.mkv");
        write(&partial, 503);
        assert_eq!(candidate(&film, &selected).unwrap().0, movie);
        selected["_wanted"][0][1] = json!(1024);
        assert_eq!(candidate(&film, &selected), Err("下载文件大小与清单不符"));
        selected["_wanted"][0][0] = json!("missing.mkv");
        assert_eq!(candidate(&film, &selected), Err("下载目录尚未同步"));
        fs::remove_file(partial).unwrap();
        assert!(folder.join("Extra/PV/PV01.mkv").exists());
        for extra in [
            "Ocean.2024.Part2.mkv",
            "Ocean.2024.Directors.Cut.mkv",
            "Ocean.2024.2160p.mkv",
            "Other.2024.mkv",
        ] {
            let file = folder.join(extra);
            write(&file, 10);
            assert_eq!(candidate(&film, &job), Err(AMBIGUOUS));
            fs::remove_file(file).unwrap();
        }
        assert_eq!(
            candidate(&json!({"kind":"movie","title":"Other","year":2024}), &job),
            Err("视频文件与订阅不匹配，请人工确认")
        );
    });
}

#[test]
fn clips_must_be_explicit_short_and_smaller_than_the_single_feature() {
    sandbox(|base| {
        let movie = base.join("Film.mkv");
        let clip = base.join("PV01.mp4");
        let film = json!({"kind":"movie","title":"Film"});
        write(&movie, 1000);
        write(&clip, 10);
        let pair = || vec![clip.clone(), movie.clone()];
        for (duration, seconds) in [(5000, 1801), (1200, 600)] {
            feature_probe(base, duration, seconds);
            assert!(feature::filter(&film, base, &mut pair()).is_err());
        }
        feature_probe(base, 1200, 20);
        write(&clip, 500);
        assert!(feature::filter(&film, base, &mut pair()).is_err());
        let mut overflow = vec![clip.clone(); 33];
        overflow.push(movie.clone());
        assert_eq!(feature::filter(&film, base, &mut overflow), Err(AMBIGUOUS));
        assert_eq!(
            feature::filter(&json!({"kind":"anime"}), base, &mut vec![clip.clone()]),
            Err(AMBIGUOUS)
        );
        write(&clip, 10);
        tool(base, "ffprobe", "exit 1");
        assert!(feature::filter(&film, base, &mut pair()).is_err());
        for label in [
            "PV03",
            "CM1",
            "NCOP",
            "特報",
            "劇場マナー",
            "宣传片",
            "映像特典",
            "预告片",
            "幕後花絮",
            "Behind the Scenes",
            "Making-of",
            "Deleted Scenes",
            "Teaser",
            "Bonus Features/z",
            "EXTRAS/PV/x",
        ] {
            let mut paths = vec![
                base.join("Trailer.Park.Boys.S01E02.mkv"),
                base.join(format!("{label}.srt")),
            ];
            feature::filter(
                &json!({"kind":"series","title":"Trailer Park Boys"}),
                base,
                &mut paths,
            )
            .unwrap();
            assert_eq!(paths.len(), 1, "{label}");
        }
        for kind in ["anime", "series"] {
            let dir = base.join("stage/season");
            let episode = dir.join("Show.S01E02.mkv");
            write(&episode, 1000);
            write(&dir.join("PV01.mp4"), 10);
            feature_probe(base, 1200, 30);
            let show = json!({"kind":kind,"season":1,"title":"Show"});
            let j = json!({"tag":"season","n":2});
            assert_eq!(candidate(&show, &j).unwrap().0, episode);
            assert!(candidate(&show, &json!({"tag":"season","n":4})).is_err());
        }
    })
}

#[test]
fn returns_the_organized_episode_and_leaves_the_download_untouched() {
    sandbox(|base| {
        let show = json!({
            "kind":"series", "ref":"tmdb:123", "title":"99.9 -刑事专业律师-",
            "originalTitle":"99.9", "season":2, "year":2016,
        });
        let job = json!({"tag":"job","n":1});
        let source = base.join("stage/job/99.9 (2016) S02E01.mkv");
        let caption = source.with_extension("zh.srt");
        write(&source, 10000);
        write(&caption, 10);
        let before = identity(&source).unwrap();
        let sub_before = identity(&caption).unwrap();
        prober(base, &metadata(1080, "3000"));
        let result = install(&show, &job, &Value::Null, None).unwrap();
        let folder = base.join("series/99.9 -刑事专业律师-/Season 02");
        let video = folder.join("99.9 -刑事专业律师- S02E01.mkv");
        let subtitle = folder.join("Subs/99.9 -刑事专业律师- S02E01.zh.srt");
        assert_eq!(result["path"], json!(video));
        assert_eq!(identity(&source).unwrap(), before);
        assert_eq!(identity(&caption).unwrap(), sub_before);
        assert_eq!(fs::read(video).unwrap(), fs::read(source).unwrap());
        assert_eq!(fs::read(subtitle).unwrap(), fs::read(caption).unwrap());
        assert_eq!(inventory(&show).unwrap(), BTreeSet::from([1]));
        assert_eq!(install(&show, &job, &Value::Null, None), Err(CONFLICT));
    });
}

#[test]
fn transfer_duration_rejects_extra_fields_and_invalid_seconds() {
    for value in ["00:01:02:03", "00:00:60", "00:00:-0.1", "00:00:NaN"] {
        assert_eq!(
            stream_duration(&json!({"tags":{"DURATION":value}})),
            None,
            "{value}"
        );
    }
}

#[test]
fn replay_confirms_only_the_original_transfer_and_its_unchanged_companions() {
    sandbox(|base| {
        let show = json!({"kind":"series","season":2,"ref":"tmdb:123","title":"99.9 -刑事专业律师-","originalTitle":"99.9","year":2016,"enabled":true});
        let job = json!({"key":"season-two","tag":"job","n":7,"url":"fixture","score":30});
        let source = base.join("stage/job/99.9 (2016) S02E07.mkv");
        let caption = source.with_extension("zh.srt");
        write(&source, 10000);
        write(&caption, 10);
        prober(base, &metadata(1080, "3000"));
        let receipt = install(&show, &job, &Value::Null, None).unwrap();
        assert_eq!(install(&show, &job, &Value::Null, None).unwrap(), receipt);
        let published = Path::new(s(&receipt["_copies"][0][2]));
        fs::remove_file(s(&receipt["path"])).unwrap();
        let replayed = install(&show, &job, &Value::Null, None).unwrap();
        assert_eq!(replayed["_copies"][0], receipt["_copies"][0]);
        fs::write(published, "手工修订").unwrap();
        assert_eq!(install(&show, &job, &Value::Null, None), Err(CONFLICT));
        assert_eq!(fs::read_to_string(published).unwrap(), "手工修订");
    });
}

#[test]
fn rejects_incomplete_delivery_bindings_and_a_replaced_destination() {
    sandbox(|base| {
        let path = base.join("copy");
        let file = File::create(&path).unwrap();
        file.set_len(50).unwrap();
        let id = identity(&path).unwrap();
        let job = json!({"tag":"delivery","key":"season","n":1,"url":"fixture"});
        for (field, value) in [
            ("tag", "".to_owned()),
            ("tag", "x".repeat(97)),
            ("url", "".to_owned()),
            ("key", "".to_owned()),
        ] {
            let mut invalid = job.clone();
            invalid[field] = json!(value);
            assert_eq!(super::replay::confirm(&invalid, &id, &path), Err(CONFLICT));
        }
        super::replay::bind(&file, &job, &id).unwrap();
        file.set_len(999).unwrap();
        assert_eq!(
            super::replay::verify_target(&job, &id, &path, id.clone()),
            Err(CONFLICT)
        );
    });
}
