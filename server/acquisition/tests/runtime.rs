//! End-to-end tests through ConnectRPC, persisted state and media files.
use chrono::Utc;
use serde_json::{Value, json};
use site::{Site, stem};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File},
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};
use support::Service;
use uuid::Uuid;

#[path = "runtime/delivery.rs"]
mod delivery;
#[path = "runtime/site.rs"]
mod site;
mod support;

type Environment = BTreeMap<String, String>;
const ROOTS: [(&str, &str); 4] = [
    ("LIBRARY", "anime"),
    ("STAGE", "stage"),
    ("MOVIE_LIBRARY", "movie"),
    ("SERIES_LIBRARY", "series"),
];
const MARKER: &str = ".media-subscriptions-root";
const CAPTION: &str = "1\n00:00:00,000 --> 00:00:00,180\n测试字幕\n";

fn media_directory(root: &Path) -> PathBuf {
    let media = if let Some(path) = env::var_os("MYMEDIA_TEST_MEDIA") {
        PathBuf::from(path)
    } else {
        let media = root.join("media");
        for (_, name) in ROOTS {
            let dir = media.join(name);
            fs::create_dir_all(&dir).unwrap();
            File::create_new(dir.join(MARKER)).unwrap();
        }
        media
    };
    // Only use an isolated, empty acceptance tree. Check before starting the
    // service or removing any completed download directories.
    assert!(media.is_absolute());
    assert_eq!(media.canonicalize().unwrap(), media);
    assert_eq!(media.file_name().unwrap(), "media");
    let expected = ROOTS
        .map(|(_, dir)| media.join(dir))
        .into_iter()
        .collect::<BTreeSet<_>>();
    let actual = media
        .read_dir()
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect::<BTreeSet<_>>();
    assert_eq!(actual, expected);
    for dir in actual {
        assert_eq!(dir.canonicalize().unwrap(), dir);
        let marker = dir.join(MARKER);
        let paths = dir
            .read_dir()
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect::<Vec<_>>();
        assert_eq!(paths, std::slice::from_ref(&marker));
        let info = marker.symlink_metadata().unwrap();
        assert!(info.is_file());
        assert_eq!(info.len(), 0);
    }
    media
}

fn environment(root: &Path, media: &Path, site: &Site) -> Environment {
    let mut config = [
        (
            "STATE",
            root.join("isolated.json").to_str().unwrap().to_owned(),
        ),
        ("TOKEN", Uuid::new_v4().simple().to_string()),
        ("QB_URL", site.url.clone()),
        ("QB_STAGE", "/stage".into()),
        ("MIN_GIB", "0".into()),
        ("MYMEDIA_METADATA_URL", site.url.clone()),
        ("MYMEDIA_METADATA_TOKEN", "fixture-metadata".into()),
        ("TMDB_API_KEY", "1".into()),
        (
            "MYMEDIA_TEST_INDEX_PORT",
            site.url.rsplit_once(':').unwrap().1.to_owned(),
        ),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect::<Environment>();
    for (key, dir) in ROOTS {
        config.insert(key.into(), media.join(dir).to_str().unwrap().into());
    }
    config
}

fn now() -> i64 {
    Utc::now().timestamp()
}
fn load(config: &Environment) -> Value {
    serde_json::from_reader(File::open(&config["STATE"]).unwrap()).unwrap()
}
fn save(config: &Environment, state: &Value) {
    fs::write(&config["STATE"], serde_json::to_vec(state).unwrap()).unwrap();
}
fn until(app: &Service, predicate: impl Fn(&Value) -> bool) -> Value {
    let start = Instant::now();
    loop {
        let view = app.post("state", json!({"_readiness":true}));
        if predicate(&view) {
            return view;
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "state did not converge: {view}"
        );
        thread::sleep(Duration::from_millis(100));
    }
}

fn verify_startup(config: &Environment, root: &Path) {
    {
        let mut missing = config.clone();
        missing.insert(
            "STATE".into(),
            root.join("unmounted.json").to_str().unwrap().into(),
        );
        missing.insert("LIBRARY".into(), String::new());
        missing.insert("AV_LIBRARY".into(), String::new());
        save(&missing, &json!({"live":true,"shows":{}}));
        let app = Service::start(&missing);
        assert_eq!(app.post("state", json!({}))["live"], true);
        app.post("pause", json!({}));
    }
    for private in ["0", "1"] {
        let mut preview = config.clone();
        preview.insert("PREVIEW".into(), "1".into());
        preview.insert("AV_PREVIEW".into(), private.into());
        preview.insert("AV_LIBRARY".into(), String::new());
        let app = Service::start(&preview);
        assert_eq!(app.expect("state", json!({}), 200)["preview"], true);
        app.expect("state", json!(["invalid"]), 400);
        app.expect("start", json!({}), 400);
    }
    let mut short = config.clone();
    short.insert("TOKEN".into(), "short".into());
    Service::start(&short).expect("state", json!({}), 401);
}

fn discover(app: &Service, query: Value) -> Value {
    let results = app.post("discover", query);
    let [show] = results.as_array().unwrap().as_slice() else {
        panic!("expected one candidate: {results}")
    };
    show.clone()
}

fn subscribe(config: &Environment, site: &Site) {
    let app = Service::start(config);
    app.auth("state", json!({}), 401, "wrong");
    app.expect("unknown", json!({}), 400);
    assert_eq!(
        app.post("state", json!({}))["downloader"]["connected"],
        true
    );
    for kind in ["movie", "series"] {
        let show = discover(&app, json!({"kind":kind,"q":"Demo","season":2}));
        if kind == "series" {
            assert_eq!(
                app.post("seasons", json!({"ref":show["ref"]})),
                json!({"seasons":[1,2]})
            );
            app.expect("saveSeasons", json!({"show":show,"seasons":[1]}), 400);
        }
        let request = if kind == "movie" {
            json!({"originalTitle":"Demo Beacon"})
        } else {
            json!({"originalTitle":"Demo Orbit","season":2})
        };
        let saved = app.post("subscribe", request.clone());
        assert_eq!(saved["added"], 1);
        let again = app.post("subscribe", request);
        assert_eq!(again["added"], 0);
        assert_eq!(again["keys"], saved["keys"]);
        app.expect("save", json!({"show":show}), 400);
    }
    app.expect("start", json!({}), 400);
    app.post("start", json!({"stopped":true}));
    let view = until(&app, |st| {
        st["jobs"].as_object().unwrap().len() == 2 && site.index().controls.len() == 2
    });
    let selected = site.index();
    assert!(
        selected
            .tasks
            .values()
            .any(|task| task["hash"] == "a".repeat(40))
    );
    assert!(
        !selected
            .tasks
            .values()
            .any(|task| task["hash"] == "e".repeat(40))
    );
    drop(selected);
    let tag = view["jobs"].as_object().unwrap().keys().next().unwrap();
    for action in ["stop", "startTask", "retry"] {
        app.post(action, json!({"tag":tag}));
    }
    assert_eq!(site.index().controls, ["start", "start", "stop", "start"]);
    app.post("pause", json!({}));
    app.expect("discover", json!({"kind":"av","q":"ZZZ005"}), 400);
}

fn switch_stalled_movie(config: &mut Environment, site: &Site) -> String {
    let mut state = load(config);
    let old = {
        let mut index = site.index();
        index.alternate_movie = true;
        let (tag, task) = index
            .tasks
            .iter_mut()
            .find(|(_, row)| row["hash"] == "a".repeat(40))
            .unwrap();
        task["state"] = json!("stalledDL");
        task["dlspeed"] = json!(0);
        tag.clone()
    };
    state["jobs"][&old]["_watch"] =
        json!({"since":now()-10,"last":now(),"point":[0,null,null,null]});
    state["live"] = json!(true);
    config.insert("QB_STALL_SECONDS".into(), "5".into());
    save(config, &state);
    {
        let app = Service::start(config);
        until(&app, |st| st["jobs"].as_object().unwrap().len() == 3);
        app.post("pause", json!({}));
    }
    let index = site.index();
    assert_eq!(index.tasks[&old]["state"], "stoppedDL");
    assert_eq!(
        index.controls,
        ["start", "start", "stop", "start", "stop", "start"]
    );
    let state = load(config);
    let next = state["jobs"][&old]["_replaced"].as_str().unwrap();
    assert_eq!(index.tasks[next]["state"], "downloading");
    old
}

fn sample_video(root: &Path) -> PathBuf {
    let file = root.join("sample.mkv");
    let mut child = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=teal:size=1920x1080:rate=5:duration=0.4",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=sample_rate=48000:channel_layout=stereo:d=0.4",
            "-c:a",
            "aac",
            "-c:v",
            "mpeg4",
            "-threads",
            "1",
        ])
        .arg(&file)
        .spawn()
        .unwrap();
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "ffmpeg failed: {status}");
            return file;
        }
        if start.elapsed() > Duration::from_secs(20) {
            let _ = child.kill();
            child.wait().unwrap();
            panic!("ffmpeg timed out");
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn stage_folder(media: &Path, tag: &str) -> PathBuf {
    assert!(tag.starts_with("af-") && tag.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'));
    let stage = media.join("stage");
    assert_eq!(stage.canonicalize().unwrap(), stage);
    stage.join(tag)
}

fn deliver(config: &Environment, site: &Site, media: &Path, sample: &Path, old: &str) -> Value {
    let mut state = load(config);
    for (tag, job) in state["jobs"].as_object().unwrap() {
        if tag == old {
            continue;
        }
        let folder = stage_folder(media, tag);
        fs::create_dir(&folder).unwrap();
        let release = folder.join("release");
        fs::create_dir(&release).unwrap();
        let name = stem(job["kind"].as_str().unwrap());
        fs::copy(sample, release.join(format!("{name}.mkv"))).unwrap();
        fs::write(release.join(format!("{name}.chs.srt")), CAPTION).unwrap();
        let mut index = site.index();
        let task = index.tasks.get_mut(tag).unwrap();
        task["progress"] = json!(1);
        task["state"] = json!("stalledUP");
    }
    state["live"] = json!(true);
    save(config, &state);
    {
        let app = Service::start(config);
        let view = until(&app, |st| {
            st["_deliveries"]
                .as_object()
                .is_some_and(|items| items.len() == 2)
        });
        assert_eq!(view["jobs"].as_object().unwrap().len(), 3);
        let compact = app.post("state", json!({"compact":true}));
        assert!(compact.get("_deliveries").is_none() && compact.get("status").is_none());
        assert!(!view.to_string().contains("magnet:"));
        assert_eq!(view["kinds"], json!(["anime", "movie", "series"]));
        app.post("pause", json!({}));
    }
    let mut result = json!({});
    let expected = fs::read(sample).unwrap();
    for (tag, job) in load(config)["jobs"].as_object().unwrap() {
        if tag == old {
            continue;
        }
        let dest = Path::new(job["path"].as_str().unwrap());
        let kind = job["kind"].as_str().unwrap();
        assert_eq!(dest.canonicalize().unwrap(), dest);
        let relative = dest.strip_prefix(media).unwrap();
        assert_eq!(fs::read(dest).unwrap(), expected);
        let parent = dest.parent().unwrap();
        let subs = parent.join("Subs");
        let file = dest.file_stem().unwrap().to_str().unwrap();
        assert_eq!(
            fs::read_to_string(subs.join(format!("{file}.chs.srt"))).unwrap(),
            CAPTION
        );
        result[kind] = json!(relative);
        let folder = stage_folder(media, tag);
        assert_eq!(folder.canonicalize().unwrap(), folder);
        fs::remove_dir_all(folder).unwrap();
    }
    assert_eq!(result.as_object().unwrap().len(), 2);
    result
}

#[test]
fn runtime() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let media = media_directory(&root);
    let site = Site::start();
    let mut config = environment(&root, &media, &site);
    verify_startup(&config, &root);
    let sample = sample_video(&root);
    site.index().sample_size = sample.metadata().unwrap().len();
    subscribe(&config, &site);
    let old = switch_stalled_movie(&mut config, &site);
    let result = deliver(&config, &site, &media, &sample, &old);
    if media.parent() == Some(root.as_path()) {
        delivery::season_pack(&config, &sample, &site);
        delivery::paused_inventory(&config, &sample);
        delivery::archive(&config, &sample, &site);
    }
    site.finish();
    if let Some(path) = env::var_os("MYMEDIA_TEST_RESULT") {
        let output = File::create_new(path).unwrap();
        serde_json::to_writer(output, &result).unwrap();
    }
}
