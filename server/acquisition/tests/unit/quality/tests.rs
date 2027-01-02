use super::timeline::tests::fixture as alternate_cuts;
use super::transaction::{Work, execute};
use super::{
    RESERVED, WAIT_FOR_SLOT, best_version, check_space, checked_sources, cleanup, command,
    describe, failover, finish, label, linked_target, make_room, plan, public, record, safe,
    snapshot, subtitles, target, update, vacancies, verify_replacement, waiting,
};
use crate::{
    Acquisition, Result,
    delivery::{identity, probe, stream_duration},
    downloads::{
        DUPLICATE, Qb, selection,
        tests::{TORRENT, raw},
        torrent_hash,
    },
    entries, merge, now, num,
    playback::tests::tool,
    recovery, rows, s,
    season_packs::tests::data,
    support::{reply, with_env, with_http},
};
use mymedia_subscriptions::feeds::quality_episode;
use rustix::fs::StatVfs;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    os::unix::fs::MetadataExt,
    path::Path,
    process::Command,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

mod failover_pg;
mod review_pg;
mod transfers_pg;

// Keep the real statvfs error path while giving simulated downloads a
// deterministic volume. Parallel builds can consume the host's 10% reserve.
pub(super) fn statvfs(path: &Path) -> rustix::io::Result<StatVfs> {
    let mut disk = rustix::fs::statvfs(path)?;
    if crate::support::config("TEST_QUALITY_DISK").is_ok() {
        disk.f_blocks = (100_u64 << 30) / disk.f_frsize;
        disk.f_bavail = disk.f_blocks / 2;
    }
    Ok(disk)
}

fn service(dir: &TempDir) -> Arc<Acquisition> {
    Acquisition::open(
        dir.path().join("quality.json"),
        "test-secret-0123456".into(),
        false,
        true,
    )
    .unwrap()
    .0
}

#[test]
fn snapshot_prioritizes_active_jobs_over_manual_and_recent_entries() {
    let mut out = json!({});
    snapshot(&json!({}), &mut out);
    assert_eq!(out, json!({}));
    let st = json!({
        "_upgrades":{"a":{"movieId":"a","tag":"task","phase":"确认","state":"等待","url":"secret"}},
        "_quality":{"manual":{"a":"A","b":"B"},"month":"2026-03","checked":3,"remaining":["a","b","c"],"later":{"c":true},
            "recent":[{"movieId":"a"},{"movieId":"b"},{"movieId":"c"}]}
    });
    snapshot(&st, &mut out);
    assert_eq!(
        out["upgrades"][0],
        json!({"movieId":"a","tag":"task","state":"确认"})
    );
    assert_eq!(out["upgrades"][1]["state"], "排队检查");
    assert_eq!(out["upgrades"][2]["movieId"], "c");
    assert_eq!(rows(&out["upgrades"]).len(), 3);
    assert_eq!(
        out["qualityScan"],
        json!({"month":"2026-03","checked":5,"pending":2,"total":6,"failed":0,"upgraded":0})
    );
    assert_eq!(public(&json!({"state":"等待"})), json!({"state":"等待"}));
}

#[test]
fn monthly_plan_prioritizes_due_jobs_and_defers_conflicting_checks() {
    let mut st = json!({"live":false});
    let month = json!({"month":"2026-06"});
    assert_eq!(plan(&mut st, &month).unwrap(), json!({}));
    st["live"] = json!(true);
    assert_eq!(plan(&mut st, &month).unwrap()["due"], true);
    assert!(plan(&mut st, &json!({"month":"2026-06","ids":1})).is_err());
    assert_eq!(
        plan(
            &mut st,
            &json!({"month":"2026-06","ids":["a","a","b",null,"c"]})
        )
        .unwrap()["itemId"],
        "a"
    );
    assert_eq!(st["_quality"]["remaining"], json!(["a", "b", "c"]));
    st["_upgrades"]["a"] = json!({});
    for i in 2..=10 {
        let id = format!("slot{i}");
        st["_upgrades"][&id] = json!({});
        st["_quality"]["retry"][id] = json!(now() + 600);
    }
    st["_quality"]["manual"] = json!({"b":"B"});
    assert_eq!(plan(&mut st, &month).unwrap()["itemId"], "a");
    st["_quality"]["retry"]["a"] = json!(now() + 600);
    assert_eq!(plan(&mut st, &month).unwrap()["itemId"], "b");
    st["_quality"]["later"]["b"] = json!(true);
    assert_eq!(plan(&mut st, &month).unwrap()["itemId"], "c");
    st["_quality"]["retry"]["c"] = json!(now() + 600);
    assert_eq!(plan(&mut st, &json!({})).unwrap(), json!({}));
    finish(&mut st, "a", "未找到更优版本", false);
    assert_eq!(plan(&mut st, &month).unwrap()["itemId"], "b");
    assert_eq!(st["_quality"]["failed"], 0);
    merge(
        &mut st["_quality"],
        json!({"owner":"b","release":"B 2160p","active":"B"}),
    );
    finish(&mut st, "b", "已升级", true);
    assert_eq!(st["_quality"]["recent"][0]["version"]["title"], "B 2160p");
    assert!(st["_quality"]["owner"].is_null());
    finish(&mut st, "c", "文件不可用", false);
    assert_eq!(st["_quality"]["checked"], 3);
    assert_eq!(st["_quality"]["failed"], 1);
    assert_eq!(st["_quality"]["upgraded"], 1);
    assert_eq!(st["_quality"]["remaining"], json!([]));
    assert_eq!(rows(&st["_quality"]["recent"]).len(), 3);
    finish(&mut st, "b", "已升级", true);
    assert_eq!(rows(&st["_quality"]["recent"]).len(), 3);
}

#[test]
fn command_handles_paused_missing_queued_busy_and_failed_targets() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir);
    let mut st = app.read();
    let mut b = json!({"_movie":{"itemId":"k","title":"Demo"},"op":"upgrade"});
    assert_eq!(command(&app, &mut st, &b).unwrap_err(), "调度已暂停");
    st["live"] = json!(true);
    assert!(command(&app, &mut st, &json!({"op":"upgrade"})).is_err());
    assert_eq!(
        command(&app, &mut st, &json!({"op":"plan"})).unwrap(),
        json!({})
    );
    let advance = json!({"op":"advance","_movie":b["_movie"]});
    assert_eq!(command(&app, &mut st, &advance).unwrap(), json!({}));
    assert_eq!(command(&app, &mut st, &b).unwrap()["queued"], true);
    assert_eq!(st["_quality"]["manual"]["k"], "Demo");
    assert_eq!(
        command(&app, &mut st, &advance).unwrap()["reason"],
        "资源检查失败"
    );
    st["_quality"]["remaining"] = json!(["k"]);
    assert_eq!(
        command(&app, &mut st, &advance).unwrap()["reason"],
        "资源检查失败"
    );
    st["_upgrades"]["k"] = json!({});
    command(&app, &mut st, &b).unwrap();
    assert!(st["_quality"]["manual"]["k"].is_null());
    assert_eq!(command(&app, &mut st, &advance).unwrap()["waiting"], true);
    assert!(num(&st["_quality"]["retry"]["k"]) > now());
    b = json!({"op":"defer","itemId":"k","busy":true});
    command(&app, &mut st, &b).unwrap();
    assert!(num(&st["_quality"]["retry"]["k"]) > now() + 500);
    b["busy"] = json!(false);
    assert_eq!(command(&app, &mut st, &b).unwrap()["reason"], "文件不可用");
}

#[test]
fn describes_release_attributes_and_prefers_seeded_compatible_upgrades() {
    let current = json!({"duration":10,"height":720,"size":100,"codec":"AVC"});
    let version = describe(
        &json!({"title":"Demo 1080p WEB-DL HEVC HDR 10bit TrueHD Atmos 简中","size":500,"seeders":1}),
        &current,
        "Demo",
    );
    assert_eq!(version["bitrate"], 400);
    assert_eq!(version["medium"], "WEB-DL");
    assert_eq!(version["codec"], "HEVC");
    assert_eq!(version["color"], "HDR");
    assert_eq!(version["depth"], "10 bit");
    assert_eq!(version["audio"], "TRUEHD / ATMOS");
    assert_eq!(version["subtitles"], "简中");
    let mut candidates = vec![
        json!({"height":1080,"seeders":0}),
        json!({"height":480,"seeders":9}),
        json!({"height":720,"size":134,"codec":"AVC"}),
        json!({"height":720,"size":135,"codec":"HEVC"}),
    ];
    assert!(best_version(&candidates, &current).is_none());
    candidates.push(json!({"height":720,"size":135,"codec":"AVC"}));
    assert_eq!(best_version(&candidates, &current).unwrap()["codec"], "AVC");
    assert_eq!(
        best_version(
            &candidates,
            &json!({"height":720,"size":100,"codec":"H264"})
        )
        .unwrap()["codec"],
        "AVC"
    );
    assert!(best_version(&candidates, &json!({"height":720,"size":100})).is_none());
    candidates.push(json!({"height":720,"size":135,"codec":"AVC","subtitles":"简中"}));
    assert_eq!(
        best_version(&candidates, &current).unwrap()["subtitles"],
        "简中"
    );
    for (codec, expected) in [("HEVC", true), ("AV1", true), ("", false), ("AVC", true)] {
        let release = json!({"height":720,"size":135,"medium":"蓝光","codec":codec});
        assert_eq!(best_version(&[release], &current).is_some(), expected);
    }
    let high = json!({"height":1080,"color":"SDR","size":200});
    assert!(
        best_version(
            std::slice::from_ref(&high),
            &json!({"height":720,"color":"HLG"})
        )
        .is_none()
    );
    assert!(best_version(&[high], &json!({"height":720,"color":"HDR PQ"})).is_none());
    assert!(
        best_version(
            &[json!({"height":720,"size":135,"codec":"HEVC"})],
            &json!({"height":720,"size":100,"codec":"H265"})
        )
        .is_some()
    );
    candidates.push(json!({"height":720,"size":135,"medium":"蓝光","codec":"AVC"}));
    assert_eq!(
        best_version(&candidates, &current).unwrap()["medium"],
        "蓝光"
    );
    assert!(
        best_version(
            std::slice::from_ref(&version),
            &json!({"height":720,"color":"HLG"})
        )
        .is_some()
    );
    candidates.push(version);
    candidates.push(json!({"height":1080,"medium":"BDRemux"}));
    assert_eq!(
        best_version(&candidates, &current).unwrap()["medium"],
        "BDRemux"
    );
}

#[test]
fn automatic_checks_reject_track_color_and_bitrate_regressions() {
    let old = json!({"width":1920,"height":1080,"duration":100,"channels":6,"languages":["und","eng"],"color":"HDR PQ","chinese":true,"codec":"AVC","bitrate":100});
    let mut good = old.clone();
    good["bitrate"] = json!(135);
    let empty = json!({});
    assert!(safe(&old, &good, &empty, true).is_ok());
    for patch in [
        json!({"duration":102}),
        json!({"width":1280}),
        json!({"height":720}),
    ] {
        let mut new = good.clone();
        merge(&mut new, patch);
        assert!(safe(&old, &new, &empty, false).is_err());
    }
    for patch in [
        json!({"color":"SDR"}),
        json!({"channels":2}),
        json!({"languages":["deu"]}),
        json!({"bitrate":134}),
        json!({"codec":"HEVC"}),
    ] {
        let mut new = good.clone();
        merge(&mut new, patch);
        assert!(safe(&old, &new, &empty, true).is_err());
        assert!(safe(&old, &new, &empty, false).is_ok());
    }
    good["codec"] = json!("HEVC");
    assert!(safe(&old, &good, &json!({"version":{"medium":"BDRemux"}}), true).is_ok());
    let mut old = old;
    merge(&mut old, json!({"color":"SDR","chinese":false}));
    merge(&mut good, json!({"height":2160,"chinese":false}));
    old["chinese"] = json!(true);
    assert!(safe(&old, &good, &empty, true).is_ok());
}

#[test]
fn revisions_change_only_matching_history_and_restore_the_previous_revision() {
    let mut st = json!({"history":{"ignored":false,"show":{"a":{"device":1,"identity":[2,3,4]},"b":{"device":1,"identity":[2,3,5]},"c":{"device":7,"identity":[2,3,4]}}}});
    let base = st["history"].clone();
    let old = json!([1, 2, 3, 4]);
    let new = json!([5, 6, 7, 8]);
    record(&mut st, "k", &old, new.clone(), "tag", Some(&old));
    assert_eq!(
        st["history"]["show"]["a"],
        json!({"device":5,"identity":[6,7,8]})
    );
    for k in ["b", "c"] {
        assert_eq!(st["history"]["show"][k], base["show"][k]);
    }
    assert_eq!(st["_revisions"]["k"][0]["tag"], "tag");
    record(&mut st, "k", &new, old, "tag", None);
    assert_eq!(st["history"], base);
    assert_eq!(st["_revisions"]["k"], json!([]));
}

fn fingerprint(file: &Path) -> String {
    let m = file.metadata().unwrap();
    format!(
        "{}:{}:{}:{}:{}",
        m.dev(),
        m.ino(),
        m.size(),
        m.mtime(),
        m.mtime_nsec()
    )
}

fn video(path: &Path, size: &str) {
    video_duration(path, size, "0.4")
}
fn video_duration(path: &Path, size: &str, duration: &str) {
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            &format!("color=c=teal:s={size}:r=5:d={duration}"),
            "-f",
            "lavfi",
            "-i",
            &format!("anullsrc=r=48000:cl=stereo:d={duration}"),
            "-c:v",
            "mpeg4",
            "-threads",
            "1",
            "-c:a",
            "aac",
        ])
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

fn with_media(test: impl FnOnce(&Arc<Acquisition>, &Path, Value)) {
    let dir = TempDir::new().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let app = service(&dir);
    let mount = |name: &str| {
        let path = root.join(name);
        fs::create_dir(&path).unwrap();
        fs::write(path.join(".media-subscriptions-root"), "").unwrap();
        path.to_str().unwrap().to_string()
    };
    let env = [
        ("LIBRARY", mount("anime")),
        ("STAGE", mount("stage")),
        ("MOVIE_LIBRARY", mount("movie")),
        ("SERIES_LIBRARY", mount("series")),
        ("AV_LIBRARY", mount(".private-video")),
        ("MIN_GIB", "0".into()),
        ("TEST_QUALITY_DISK", "1".into()),
        ("QB_URL", "http://localhost:8080".into()),
        ("QB_STAGE", "/stage".into()),
    ];
    let file = root.join("movie/Demo.mkv");
    video(&file, "128x72");
    let item = json!({"itemId":"k","kind":"movie","title":"Demo","relative":"Demo.mkv","ref":"tmdb:1","year":"2020","fingerprint":fingerprint(&file)});
    with_env(
        &env.iter()
            .map(|(key, val)| (*key, val.as_str()))
            .collect::<Vec<_>>(),
        || test(&app, &root, item),
    );
}

#[test]
fn targets_bind_to_a_real_file_and_reject_stale_fingerprints_and_unsafe_paths() {
    with_media(|_, root, item| {
        let (path, id, show) = target(&item).unwrap();
        assert_eq!(show["year"], 2020);
        assert_eq!(identity(&path).unwrap(), id);
        for patch in [
            json!({"relative":"../Demo.mkv"}),
            json!({"relative":"Demo.txt"}),
            json!({"fingerprint":"invalid"}),
            json!({"fingerprint":"1:2"}),
            json!({"fingerprint":"1:2:3:4:5"}),
        ] {
            let mut invalid = item.clone();
            merge(&mut invalid, patch);
            assert!(target(&invalid).is_err());
        }
        for (name, patch, kind, expected) in [
            (
                "anime",
                json!({"kind":"anime","ref":"bangumi:2","episode":"2","season":"3"}),
                "anime",
                "Demo · S3 E2",
            ),
            (
                ".private-video",
                json!({"kind":"av","ref":"av:DEMO-101","title":"DEMO-101"}),
                "av",
                "私密视频",
            ),
            (
                "series",
                json!({"episode":"1","season":"1"}),
                "series",
                "Demo · S1 E1",
            ),
        ] {
            let copy = root.join(name).join("Demo.mkv");
            fs::hard_link(&path, &copy).unwrap();
            let mut other = item.clone();
            merge(&mut other, patch);
            assert_eq!(target(&other).unwrap().2["kind"], kind);
            assert_eq!(label(&other), expected);
        }
        assert!(check_space(&root.join("missing"), 1).is_err());
        assert!(check_space(root, 0).is_err());
        assert!(check_space(root, 20 << 30).is_ok());
        assert!(check_space(root, (20 << 30) + 1).is_err());
        assert!(check_space(root, u64::MAX).is_err());
        let checked = identity(&path).unwrap();
        fs::write(&path, "changed").unwrap();
        assert!(verify_replacement("advance", &json!({}), &path, &checked).is_err());
    });
}

#[test]
fn anime_search_excludes_other_episodes_and_cuts_and_limits_cached_choices() {
    with_media(|app, root, mut item| {
        fs::hard_link(root.join("movie/Demo.mkv"), root.join("anime/Demo.mkv")).unwrap();
        merge(
            &mut item,
            json!({"kind":"anime","ref":"bangumi:123","episode":"2","season":"1"}),
        );
        let mut cache = json!({"expired":{"until":0}});
        for i in 0..1000 {
            cache[format!("old-{i}")] = json!({"until":now()+800});
        }
        *app.choices.lock().unwrap() = cache;
        let mut rss = String::from(
            "<rss><channel><item><title>Demo S01E01</title></item><item><title>Demo S01E02 Upscale</title></item>",
        );
        for i in 1..=151 {
            rss.push_str(&format!("<item><title>Demo S01E02 1080p {i}</title><link>https://example.invalid/{i}</link></item>"));
        }
        rss.push_str("</channel></rss>");
        with_http(
            move |req| match req.url().path() {
                "/rss/anime.xml" => Ok(axum::http::Response::new(rss.clone()).into()),
                _ => Err("offline"),
            },
            || {
                let result =
                    command(app, &mut app.read(), &json!({"op":"search","_movie":item})).unwrap();
                let versions = rows(&result["versions"]);
                assert_eq!(versions.len(), 150);
                assert_eq!(versions[0]["source"], "AniBT");
                assert_eq!(versions[0]["title"], "Demo S01E02 1080p 1");
                let cache = app.choices.lock().unwrap();
                assert_eq!(entries(&cache).count(), 1000);
                assert!(cache.get("expired").is_none());
                for version in versions {
                    assert_eq!(cache[s(&version["choice"])]["movie"], item);
                }
            },
        );
    });
}

fn task(tag: &str, state: &str) -> Value {
    json!({"tags":tag,"hash":"a".repeat(40),"save_path":format!("/stage/{tag}"),"state":state,"dlspeed":500,"progress":if state=="stalledUP"{1.0}else{0.3}})
}

fn job(item: &Value) -> Value {
    json!({"tag":"upgrade-1","hash":"a".repeat(40),"original":target(item).unwrap().1,"ref":item["ref"],"at":now(),"movieId":item["itemId"],"title":label(item)})
}

fn with_provider<T>(list: Value, tasks: Value, test: impl FnOnce() -> T) -> T {
    with_http(
        move |req| match req.url().path() {
            "/service/search" => reply(json!({"torrents":list})),
            "/api/v2/torrents/info" => reply(tasks.clone()),
            "/api/v2/torrents/add" | "/api/v2/torrents/delete" => {
                Ok(axum::http::Response::new("Ok.".to_string()).into())
            }
            other => panic!("unexpected path {other}"),
        },
        test,
    )
}

fn release(size: u64) -> Value {
    json!({"name":"Demo.2020.1080p","infohash":"a".repeat(40),"size_bytes":size,"seeders":4})
}

fn run(app: &Acquisition, st: &mut Value, item: &Value, op: &str, tag: &str) -> Result<Value> {
    command(app, st, &json!({"_movie":item,"op":op,"tag":tag}))
}

#[test]
fn download_is_bound_to_movie_choice_liveness_and_expiration() {
    with_media(|app, _, mut item| {
        let mut st = app.read();
        let mut req = json!({"_movie":item,"op":"download","choice":"missing"});
        assert!(command(app, &mut st, &req).is_err());
        st["live"] = json!(true);
        assert_eq!(
            command(app, &mut st, &req).unwrap_err(),
            "版本选择已失效，请重新搜索"
        );
        app.choices.lock().unwrap()["expired"] = json!({"movie":item,"until":now()-1});
        req["choice"] = json!("expired");
        assert_eq!(
            command(app, &mut st, &req).unwrap_err(),
            "版本选择已失效，请重新搜索"
        );
        with_provider(json!([release(4000)]), json!([]), || {
            let options = run(app, &mut st, &item, "search", "").unwrap();
            assert_eq!(options["versions"][0]["title"], "Demo.2020.1080p");
            req["choice"] = options["versions"][0]["choice"].clone();
            let mut busy = st.clone();
            busy["shows"]["s"] = json!({"kind":"anime"});
            busy["jobs"]["new"] = json!({"key":"s","state":"下载中"});
            with_env(&[("DOWNLOAD_CONCURRENCY", "2")], || {
                with_provider(json!([]), json!([task("external", "downloading")]), || {
                    assert_eq!(command(app, &mut busy, &req), Err(RESERVED));
                    assert!(busy["_upgrades"]["k"].is_null());
                })
            });
            let response = command(app, &mut st, &req).unwrap();
            assert!(
                response["job"]["tag"]
                    .as_str()
                    .unwrap()
                    .starts_with("upgrade-")
            );
            assert_eq!(response["job"]["state"], "等待下载器确认");
            assert!(command(app, &mut st, &req).is_err());
        });
        item["title"] = json!("Other");
        assert!(run(app, &mut st, &item, "cancel", "stale").is_err());
    });
}

#[test]
fn update_requires_verified_tasks_and_reports_progress_or_missing_jobs() {
    with_env(&[("QB_STAGE", "/stage")], || {
        let mut j = json!({"tag":"upgrade-1","hash":"a".repeat(40)});
        assert!(update(&mut j, &[]).unwrap().is_none());
        assert_eq!(j["state"], "等待下载器确认");
        for (state, expected) in [
            ("error", "异常"),
            ("downloading", "下载中"),
            ("stalledUP", "待核验"),
        ] {
            let t = task("upgrade-1", state);
            assert_eq!(update(&mut j, std::slice::from_ref(&t)).unwrap(), Some(t));
            assert_eq!(j["state"], expected);
            assert_eq!(j["speed"], if state == "stalledUP" { 0 } else { 500 });
        }
        j["hash"] = json!("b".repeat(40));
        assert!(update(&mut j, &[task("upgrade-1", "stalledUP")]).is_err());
    });
}

#[test]
fn pending_jobs_can_be_cancelled_and_stale_jobs_cannot_replace_a_changed_target() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        let tag = "upgrade-1";
        st["_upgrades"]["k"] = job(&item);
        with_provider(json!([]), json!([]), || {
            let status = run(app, &mut st, &item, "status", "").unwrap();
            assert_eq!(status["job"]["state"], "等待下载器确认");
            assert_eq!(
                run(app, &mut st, &item, "advance", "").unwrap()["waiting"],
                true
            );
            assert!(num(&st["_quality"]["retry"]["k"]) > now());
            assert_eq!(
                run(app, &mut st, &item, "inspect", tag).unwrap_err(),
                "下载尚未完成"
            );
            for key in ["original", "ref"] {
                st["_upgrades"]["k"][key] = json!("stale");
                assert_eq!(
                    run(app, &mut st, &item, "inspect", tag).unwrap_err(),
                    "原电影已改变，请取消本次升级"
                );
                st["_upgrades"]["k"] = job(&item);
            }
            run(app, &mut st, &item, "cancel", tag).unwrap();
            assert!(st["_upgrades"]["k"].is_null());
        });
        st["_upgrades"]["k"] = job(&item);
        st["_upgrades"]["k"]["at"] = json!(now() - 49 * 3600);
        with_provider(json!([]), json!([task(tag, "downloading")]), || {
            assert_eq!(
                run(app, &mut st, &item, "advance", "").unwrap()["waiting"],
                true
            );
        });
        with_provider(json!([]), json!([]), || {
            assert_eq!(
                run(app, &mut st, &item, "advance", "").unwrap()["reason"],
                "下载超时，保留原版"
            );
            assert!(st["_upgrades"]["k"].is_null());
        });
    });
}

#[test]
fn manual_replacement_requires_inspection_and_restore_verifies_the_backup() {
    with_media(|app, root, mut item| {
        let mut st = app.read();
        let tag = "upgrade-1";
        let path = root.join("movie/Demo.mkv");
        let original = fs::read(&path).unwrap();
        assert_eq!(
            run(app, &mut st, &item, "status", "").unwrap()["current"]["height"],
            72
        );
        assert!(run(app, &mut st, &item, "restore", tag).is_err());
        let stage = root.join("stage").join(tag);
        fs::create_dir(&stage).unwrap();
        let source = stage.join("Demo.2020.1080p.mkv");
        video(&source, "256x144");
        st["_upgrades"]["k"] = job(&item);
        with_provider(json!([]), json!([task(tag, "stalledUP")]), || {
            for op in ["replace", "restore"] {
                assert_eq!(
                    run(app, &mut st, &item, op, tag).unwrap_err(),
                    "请先核验新文件并确认替换"
                );
            }
            assert_eq!(
                run(app, &mut st, &item, "inspect", tag).unwrap()["actual"]["height"],
                144
            );
            assert_eq!(
                run(app, &mut st, &item, "replace", tag).unwrap()["changed"],
                true
            );
        });
        assert_eq!(fs::read(&path).unwrap(), fs::read(&source).unwrap());
        item["fingerprint"] = json!(fingerprint(&path));
        assert_eq!(
            run(app, &mut st, &item, "status", "").unwrap()["restore"],
            tag
        );
        assert!(run(app, &mut st, &item, "restore", "unknown").is_err());
        let revisions = st["_revisions"].clone();
        st["_revisions"]["k"][0]["tag"] = json!("../invalid");
        assert_eq!(
            run(app, &mut st, &item, "restore", "../invalid").unwrap_err(),
            "无效备份"
        );
        st["_revisions"] = revisions.clone();
        st["_revisions"]["k"][0]["original"] = Value::Null;
        assert_eq!(
            run(app, &mut st, &item, "restore", tag).unwrap_err(),
            "备份已变动，无法恢复"
        );
        st["_revisions"] = revisions;
        assert_eq!(
            run(app, &mut st, &item, "restore", tag).unwrap()["changed"],
            true
        );
        assert_eq!(fs::read(path).unwrap(), original);
        assert_eq!(st["_revisions"]["k"], json!([]));
    });
}

#[test]
fn parallel_reviews_fill_slots_once_across_queues_even_when_downloads_are_full() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir);
    let mut st = json!({"live":true,"_upgrades":{"active":{},"second":{},"third":{},"fourth":{},"fifth":{},"sixth":{},"seventh":{},"eighth":{},"ninth":{},"tenth":{}},
        "_quality":{"manual":{"manual":"M"},"retry":{"retry":now()+600},"later":{"waiting":true},
            "recheck":["busy","active","manual","retry","waiting","a","a","b"],
            "remaining":["active","month","b"]}});
    app.commit(&st).unwrap();
    let busy = HashSet::from(["busy".to_owned()]);
    assert_eq!(
        app.quality_checks(&busy, 4, 0),
        ["manual", "month", "a", "b"]
    );
    assert!(app.quality_checks(&busy, 0, 0).is_empty());
    st["_upgrades"] = json!({});
    app.commit(&st).unwrap();
    assert_eq!(app.quality_checks(&busy, 1, 0), ["waiting"]);
    st["live"] = json!(false);
    app.commit(&st).unwrap();
    assert!(app.quality_checks(&busy, 4, 0).is_empty());
}

#[test]
fn review_queues_a_candidate_without_a_download_slot_and_submits_it_only_once() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        st["_quality"]["recheck"] = json!(["k"]);
        for id in ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"] {
            st["_upgrades"][id] = json!({"at":now()});
            st["_quality"]["retry"][id] = json!(now() + 600);
        }
        app.commit(&st).unwrap();
        let owner = app.clone();
        with_http(
            move |req| {
                assert_eq!(req.url().path(), "/service/search");
                let _guard = owner.writer.try_lock().unwrap();
                let mut updated = owner.read();
                updated["_quality"]["manual"]["another"] = json!("keep");
                owner.commit(&updated).unwrap();
                reply(json!({"torrents":[release(4000)]}))
            },
            || app.check_quality(&item).unwrap(),
        );
        let mut st = app.read();
        assert_eq!(st["_quality"]["later"]["k"], true);
        assert_eq!(st["_quality"]["manual"]["another"], "keep");
        assert!(st["_upgrades"]["k"].is_null());
        let next = json!({"op":"plan","transfers":true});
        assert_eq!(command(app, &mut st, &next).unwrap(), json!({}));
        let advance = json!({"op":"advance","transfers":true,"_movie":item});
        assert_eq!(command(app, &mut st, &advance).unwrap(), json!({}));
        st["_upgrades"] = json!({});
        assert_eq!(command(app, &mut st, &next).unwrap()["itemId"], "k");
        with_http(
            |req| match req.url().path() {
                "/api/v2/torrents/info" => reply(json!([])),
                "/api/v2/torrents/add" => raw("Ok."),
                other => panic!("unexpected request {other}"),
            },
            || assert_eq!(command(app, &mut st, &advance).unwrap()["waiting"], true),
        );
        assert!(st["_upgrades"]["k"].is_object());
        assert!(app.quality_ready.lock().unwrap().is_empty());
    });
}

#[test]
fn cancelling_during_lookup_discards_the_in_flight_result() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        st["_quality"]["recheck"] = json!(["k"]);
        app.commit(&st).unwrap();
        let owner = app.clone();
        with_http(
            move |_| {
                let _guard = owner.writer.try_lock().unwrap();
                let mut updated = owner.read();
                updated["_quality"]["recheck"] = json!([]);
                owner.commit(&updated).unwrap();
                reply(json!({"torrents":[release(4000)]}))
            },
            || app.check_quality(&item).unwrap(),
        );
        assert_eq!(app.read()["_quality"]["recheck"], json!([]));
        assert!(app.read()["_quality"]["later"]["k"].is_null());
        assert!(app.quality_ready.lock().unwrap().is_empty());
    });
}

#[test]
fn automatic_search_distinguishes_source_failures_missing_upgrades_and_contention() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        let advance = |st: &mut Value| {
            run(app, st, &item, "upgrade", "").unwrap();
            run(app, st, &item, "advance", "").unwrap()
        };
        with_http(
            |_| Err("offline"),
            || assert_eq!(advance(&mut st)["reason"], "资源检查失败"),
        );
        with_provider(json!([]), json!([]), || {
            assert_eq!(advance(&mut st)["reason"], "未找到更优版本")
        });
        with_provider(json!([release(0)]), json!([]), || {
            assert_eq!(advance(&mut st)["reason"], "资源检查失败")
        });
        let mut refused = st.clone();
        with_http(
            |req| match req.url().path() {
                "/service/search" => reply(json!({"torrents":[release(4000)]})),
                "/api/v2/torrents/info" => reply(json!([])),
                "/api/v2/torrents/add" => raw("Fails."),
                _ => panic!(),
            },
            || {
                assert_eq!(advance(&mut refused)["retrying"], true);
                assert_eq!(
                    refused["_quality"]["switch"]["k"]["transferDetail"],
                    "qBittorrent 拒绝任务"
                );
            },
        );
        st["_upgrades"] =
            json!({"a":{},"b":{},"c":{},"d":{},"e":{},"f":{},"g":{},"h":{},"i":{},"j":{}});
        with_provider(json!([release(4000)]), json!([]), || {
            assert_eq!(advance(&mut st), json!({}))
        });
        assert_eq!(st["_quality"]["later"]["k"], true);
    });
}

#[test]
fn automatic_upgrade_submits_and_publishes_a_measured_resolution_increase() {
    with_media(|app, root, mut item| {
        item["resumeCount"] = json!(0);
        let mut st = app.read();
        st["live"] = json!(true);
        st["_quality"]["remaining"] = json!(["k"]);
        with_provider(json!([release(4000)]), json!([]), || {
            assert_eq!(
                run(app, &mut st, &item, "advance", "").unwrap()["waiting"],
                true
            );
        });
        let tag = s(&st["_upgrades"]["k"]["tag"]).to_string();
        let stage = root.join("stage").join(&tag);
        fs::create_dir(&stage).unwrap();
        let source = stage.join("Demo.2020.1080p.mkv");
        video(&source, "256x144");
        with_provider(json!([]), json!([task(&tag, "stalledUP")]), || {
            assert_eq!(
                run(app, &mut st, &item, "advance", "").unwrap(),
                json!({"changed":true,"reason":"已升级"})
            );
        });
        assert_eq!(
            fs::read(root.join("movie/Demo.mkv")).unwrap(),
            fs::read(source).unwrap()
        );
        assert_eq!(st["_quality"]["upgraded"], 1);
        assert_eq!(
            st["_quality"]["recent"][0]["version"]["title"],
            "Demo.2020.1080p"
        );
        assert!(st["_upgrades"]["k"].is_null());
    });
}

#[test]
fn private_versions_hide_the_identifier_in_results_and_queued_jobs() {
    with_media(|app, root, mut item| {
        fs::hard_link(
            root.join("movie/Demo.mkv"),
            root.join(".private-video/Demo.mkv"),
        )
        .unwrap();
        merge(
            &mut item,
            json!({"kind":"av","title":"DEMO-101","ref":"av:DEMO-101"}),
        );
        let mut st = app.read();
        st["live"] = json!(true);
        with_env(&[("AV_SOURCE", "torrents-csv")], || {
            with_provider(
                json!([{"name":"DEMO-101","infohash":"a".repeat(40)}]),
                json!([]),
                || {
                    let result = run(app, &mut st, &item, "search", "").unwrap();
                    assert!(s(&result["versions"][0]["title"]).starts_with("私密视频 "));
                    assert!(!result.to_string().contains("DEMO-101"));
                    let job=command(app,&mut st,&json!({"op":"download","_movie":item,"choice":result["versions"][0]["choice"]})).unwrap();
                    assert!(!job.to_string().contains("DEMO-101"));
                },
            )
        });
    });
}

#[test]
fn accepts_different_containers_and_limits_transient_retries() {
    let mkv = json!({"medium":"MKV","subtitleCount":5,"height":1080});
    for title in [
        "BDRip BIG5 1080P HEVC MP4",
        "[內嵌] 2160p",
        "video_MP4",
        "hardSub MKV",
    ] {
        assert!(best_version(&[json!({"title":title,"height":2160})], &mkv).is_some());
    }
    with_media(|app, root, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        st["_upgrades"]["k"] = job(&item);
        st["_quality"]["remaining"] = json!(["k", "next"]);
        with_provider(json!([]), json!([task("upgrade-1", "stalledUP")]), || {
            for _ in 0..3 {
                assert_eq!(
                    run(app, &mut st, &item, "advance", "").unwrap()["waiting"],
                    true
                );
            }
            let result = run(app, &mut st, &item, "advance", "").unwrap();
            assert!(s(&result["reason"]).contains("下载目录尚未同步"));
            assert_eq!(plan(&mut st, &json!({})).unwrap()["itemId"], "next");
            let dir = root.join("stage/upgrade-1");
            fs::create_dir(&dir).unwrap();
            video(&dir.join("Demo.2020.mp4"), "96x54");
            st["_upgrades"]["k"] = job(&item);
            let result = run(app, &mut st, &item, "advance", "").unwrap();
            assert!(s(&result["reason"]).contains("分辨率降低"));
            assert_eq!(st["_quality"]["recent"][0]["state"], result["reason"]);
            assert!(st["_upgrades"]["k"].is_null());
            assert!(st["_quality"]["retry"]["k"].is_null());
            assert!(target(&item).is_ok());
            fs::remove_file(dir.join("Demo.2020.mp4")).unwrap();
            video(&dir.join("Demo.2020.mp4"), "256x144");
            let old = root.join("movie/Demo.mp4");
            video(&old, "128x72");
            let mut mp4 = item.clone();
            mp4["relative"] = json!("Demo.mp4");
            mp4["fingerprint"] = json!(fingerprint(&old));
            st["_upgrades"]["k"] = job(&mp4);
            let upgraded = run(app, &mut st, &mp4, "advance", "").unwrap();
            assert_eq!(upgraded["changed"], true, "{upgraded}");
        });
    });
}

#[test]
fn preserves_selectable_subtitles_and_fonts_only_on_matching_timelines() {
    assert!(!subtitles::aligned(&[], &[]));
    assert!(!subtitles::aligned(&[0.; 8000], &[0.; 8000]));
    let empty = json!({});
    assert!(subtitles::verify_tracks(&json!({"subtitleCount":1}), &empty, &empty).is_err());
    with_media(|app, root, mut item| {
        let old = root.join("movie/Demo.mkv");
        let folder = root.join("stage/upgrade-1");
        fs::create_dir(&folder).unwrap();
        let src = folder.join("Demo.2020.mkv");
        let captions = root.join("sub.srt");
        fs::write(&captions, "1\n00:00:01,000 --> 00:00:03,000\n测试\n").unwrap();
        let font = root.join("test.ttf");
        fs::write(&font, b"test attachment").unwrap();
        for (file, size) in [(&old, "128x72"), (&src, "256x144")] {
            let mut cmd = Command::new("ffmpeg");
            cmd.args([
                "-nostdin",
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                &format!("color=s={size}:r=5:d=10"),
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=400:duration=10",
            ]);
            if file == &old {
                cmd.arg("-i")
                    .arg(&captions)
                    .args([
                        "-map",
                        "0:v",
                        "-map",
                        "1:a",
                        "-map",
                        "2:s",
                        "-map",
                        "2:s",
                        "-c:s",
                        "ass",
                        "-metadata:s:a",
                        "language=jpn",
                        "-metadata:s:s",
                        "language=chi",
                        "-metadata:s:s:0",
                        "title=简体",
                        "-attach",
                    ])
                    .arg(&font)
                    .args(["-metadata:s:t", "mimetype=font/ttf"]);
            }
            assert!(
                cmd.args(["-c:v", "mpeg4", "-threads", "1", "-c:a", "flac"])
                    .arg(file)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        assert!(subtitles::synchronize(&old, &src, 10., 11.).is_err());
        let silent = root.join("silent.mkv");
        video_duration(&silent, "256x144", "10");
        assert!(subtitles::synchronize(&old, &silent, 10., 10.).is_err());
        let mut actual = probe(&silent).unwrap();
        for langs in [
            json!(["jpn", "eng"]),
            json!(["und"]),
            json!(["bogus"]),
            json!(["jpn"]),
        ] {
            subtitles::recover_language(
                &old,
                &silent,
                &json!({"languages":langs,"duration":10}),
                &mut actual,
            );
            assert!(actual["_language"].is_null());
        }
        let old_info = probe(&old).unwrap();
        assert!(
            safe(&old_info, &actual, &Value::Null, true)
                .unwrap_err()
                .contains("缺少语言标签")
        );
        actual["languages"] = json!(["eng"]);
        subtitles::recover_language(&old, &silent, &old_info, &mut actual);
        assert_eq!(actual["languages"], json!(["eng"]));
        item["fingerprint"] = json!(fingerprint(&old));
        let mut st = app.read();
        st["live"] = json!(true);
        with_provider(json!([]), json!([task("upgrade-1", "stalledUP")]), || {
            st["_upgrades"]["k"] = job(&item);
            st["_upgrades"]["k"]["version"]["title"] = json!("1080p 内嵌");
            let result = run(app, &mut st, &item, "advance", "").unwrap();
            assert_eq!(result["changed"], true, "{result}");
        });
        let result = probe(&old).unwrap();
        assert_eq!(result["languages"], json!(["jpn"]));
        assert_eq!(result["subtitleCount"], 2);
        assert_eq!(result["attachmentCount"], 1);
        assert_eq!(result["chinese"], true);
        assert_eq!(result["height"], 144);
        assert_eq!(probe(&src).unwrap()["subtitleCount"], 0);
        assert_eq!(
            probe(&root.join("movie/.quality-upgrade-1.bak")).unwrap()["height"],
            72
        );
    });
}

#[test]
fn upgrade_starts_only_after_selecting_a_unique_feature() {
    with_media(|app, _, item| {
        for case in ["ready", "ambiguous", "waiting", "offline"] {
            let mut st = app.read();
            st["live"] = json!(true);
            st["_upgrades"]["k"] = job(&item);
            st["_upgrades"]["k"]["_selectFeature"] = json!({"kind":"movie"});
            let mut t = task("upgrade-1", "stoppedDL");
            t["progress"] = json!(0);
            with_http(
                move |req| match req.url().path() {
                    "/api/v2/torrents/info" => reply(json!([t])),
                    "/api/v2/torrents/files" => match case {
                        "offline" => Err("网络异常"),
                        "waiting" => reply(json!([])),
                        "ambiguous" => {
                            reply(json!([{"name":"Trailer.mp4","size":10,"index":0,"priority":1}]))
                        }
                        _ => reply(
                            json!([{"name":"Demo.2020.mkv","index":5,"priority":1,"size":100}]),
                        ),
                    },
                    "/api/v2/torrents/start" if case == "ready" => reply(json!({})),
                    p => panic!("{p}"),
                },
                || run(app, &mut st, &item, "advance", "").unwrap(),
            );
            match case {
                "ready" => assert_eq!(
                    st["_upgrades"]["k"]["_wanted"],
                    json!([["Demo.2020.mkv", 100]])
                ),
                "ambiguous" => {
                    assert!(s(&st["_quality"]["recent"][0]["state"]).contains("未启动下载"))
                }
                "offline" => assert_eq!(st["_upgrades"]["k"]["verificationRetries"], 1),
                _ => assert!(st["_upgrades"]["k"]["_selectFeature"].is_object()),
            }
        }
    });
}

const REJECTED: &str = "upgrade-11111111111111111111111111111111";
fn cleanup_run(app: &Acquisition, st: &mut Value, tasks: Value, files: Value, allow_delete: bool) {
    let qb = Qb::connect(1).unwrap();
    with_http(
        move |req| match req.url().path() {
            "/api/v2/torrents/info" => reply(tasks.clone()),
            "/api/v2/torrents/files" => reply(files.clone()),
            "/api/v2/torrents/delete" if allow_delete => {
                assert_eq!(
                    req.body().unwrap().as_bytes().unwrap(),
                    format!("hashes={}&deleteFiles=false", "a".repeat(40)).as_bytes()
                );
                reply(json!({}))
            }
            other => panic!("unexpected {other}"),
        },
        || cleanup::tick(app, &qb, st).unwrap(),
    );
}
fn pending(app: &Acquisition) -> Value {
    let mut st = app.read();
    st["jobs"] = json!({});
    st["_upgrades"] = json!({});
    st["_revisions"] = json!({});
    st["_quality"]["cleanup"] = json!({REJECTED:{"tag":REJECTED,"_expected":"a".repeat(40)}});
    st
}
#[test]
fn reclaims_only_rejected_upgrade_files_after_downloader_confirmation() {
    with_media(|app, root, item| {
        for variant in ["stale", "reference", "unconfirmed"] {
            let mut state = app.read();
            state["live"] = json!(true);
            let mut j = job(&item);
            merge(
                &mut j,
                json!({"tag":REJECTED,"_expected":"a".repeat(40),"verificationRetries":3}),
            );
            let mut t = task(REJECTED, "stalledUP");
            match variant {
                "stale" => j["original"] = json!([]),
                "reference" => j["ref"] = json!("another"),
                _ => t["hash"] = json!("b".repeat(40)),
            }
            state["_upgrades"]["k"] = j;
            with_provider(json!([]), json!([t]), || {
                run(app, &mut state, &item, "advance", "").unwrap()
            });
            assert!(state["_quality"]["cleanup"].is_null());
        }
        let mut st = app.read();
        st["live"] = json!(true);
        let folder = root.join("stage").join(REJECTED);
        fs::create_dir_all(folder.join("season")).unwrap();
        let file = folder.join("season/Demo.2020.mkv");
        video(&file, "96x54");
        let len = file.metadata().unwrap().len();
        let fragment = folder.join("season/other.mkv");
        fs::write(&fragment, "partial").unwrap();
        let note = folder.join("keep.txt");
        fs::write(&note, "external").unwrap();
        let mut t = task(REJECTED, "stoppedUP");
        t["progress"] = json!(1);
        let mut j = job(&item);
        merge(
            &mut j,
            json!({"tag":REJECTED,"_expected":"a".repeat(40),"_wanted":[["season/Demo.2020.mkv",len]]}),
        );
        st["_upgrades"]["k"] = j;
        app.commit(&st).unwrap();
        with_provider(json!([]), json!([t]), || {
            let r = app
                .command("quality", &json!({"op":"advance","_movie":item}))
                .unwrap();
            assert!(s(&r["reason"]).contains("分辨率降低"));
        });
        let mut st = app.read();
        assert_eq!(st["_quality"]["cleanup"][REJECTED]["empty"], false);
        let files = json!([{"name":"season/Demo.2020.mkv","size":len,"priority":1},{"name":"season/other.mkv","size":100,"priority":0},{"name":"season/absent.mkv","size":40,"priority":0}]);
        cleanup_run(app, &mut st, json!([t]), files.clone(), true);
        assert!(file.is_file());
        let mut restarted = app.read();
        assert!(restarted["_quality"]["cleanup"][REJECTED]["files"].is_object());
        restarted["_quality"]["cleanup"][REJECTED]["retry"] = json!(0);
        cleanup_run(app, &mut restarted, json!([t]), files, true);
        restarted["_quality"]["cleanup"][REJECTED]["retry"] = json!(0);
        cleanup_run(app, &mut restarted, json!([]), json!([]), false);
        assert!(!file.exists() && !fragment.exists() && !folder.join("season").exists());
        assert_eq!(fs::read_to_string(note).unwrap(), "external");
        assert!(target(&item).is_ok());
        assert_eq!(restarted["_quality"]["cleanup"], json!({}));
        assert!(s(&restarted["_quality"]["recent"][0]["state"]).contains("分辨率降低"));
    });
}

#[test]
fn cleanup_refuses_shared_changed_unsafe_or_unbound_files() {
    with_media(|app, root, _| {
        let base = root.join("stage").join(REJECTED);
        fs::create_dir(&base).unwrap();
        let file = base.join("Demo.mkv");
        fs::write(&file, "demo").unwrap();
        let valid = json!({"name":"Demo.mkv","size":4,"priority":1});
        let task = task(REJECTED, "stalledUP");
        for case in [
            "id",
            "tag",
            "hash",
            "active",
            "active_hash",
            "revision",
            "other_hash",
            "other_path",
            "other_content",
            "unrelated",
            "multiple_tags",
            "wrong_state",
            "changed",
            "missing",
            "missing_manifest",
            "traversal",
            "parent",
            "duplicate",
            "empty",
            "size",
            "partial",
            "hardlink",
            "symlink",
            "capture_changed",
            "badname",
            "pending",
            "hijacked",
            "download",
            "progress",
            "giveup",
            "unconfirmed",
            "gone",
            "folder",
            "afterlink",
            "aftersymlink",
            "notdir",
            "final_ack",
        ] {
            let mut st = pending(app);
            let mut tasks = json!([task]);
            let mut files = json!([valid]);
            let r = &mut st["_quality"]["cleanup"][REJECTED];
            let mut delete = false;
            match case {
                "id" => r["tag"] = json!("other"),
                "tag" => {
                    st["_quality"]["cleanup"] = json!({"bad":{"tag":"bad"}});
                }
                "hash" => r["_expected"] = json!(""),
                "active" => st["_upgrades"] = json!({"k":{"tag":REJECTED}}),
                "active_hash" => st["jobs"] = json!({"j":{"tag":"foo","_expected":"a".repeat(40)}}),
                "revision" => st["_revisions"] = json!({"k":[{"tag":REJECTED}]}),
                "other_hash" => tasks = json!([{"tags":"x","hash":"a".repeat(40)}]),
                "other_path" => {
                    tasks = json!([{"tags":"x","save_path":format!("/stage/{REJECTED}/dir")}])
                }
                "other_content" => {
                    tasks =
                        json!([{"tags":"x","content_path":format!("/stage/{REJECTED}/Demo.mkv")}])
                }
                "unrelated" => {
                    tasks = json!([{"tags":"x","save_path":"/other"}]);
                    st["jobs"] = json!({"j":{"tag":"j"}});
                    st["_revisions"] = json!({"k":[{"tag":"keep"}]});
                }
                "multiple_tags" => tasks[0]["tags"] = json!(format!("{REJECTED}, other")),
                "wrong_state" => tasks[0]["state"] = json!("downloading"),
                "changed" => {
                    tasks = json!([]);
                    r["files"] = json!({"Demo.mkv":[0,1]});
                }
                "missing" => tasks = json!([]),
                "missing_manifest" => files = json!([{"name":"missing.mkv","priority":1,"size":1}]),
                "traversal" => files[0]["name"] = json!("../Demo.mkv"),
                "parent" => {
                    tasks = json!([]);
                    r["files"] = json!({"/outside":[]});
                }
                "duplicate" => files = json!([valid, valid]),
                "empty" => files = json!([]),
                "size" => files[0]["size"] = json!(3),
                "partial" => {
                    files[0]["size"] = json!(2);
                    files[0]["priority"] = json!(0);
                }
                "hardlink" => fs::hard_link(&file, base.join("link")).unwrap(),
                "symlink" => {
                    std::os::unix::fs::symlink(&file, base.join("link")).unwrap();
                    files[0]["name"] = json!("link");
                }
                "capture_changed" => r["files"] = json!({}),
                "badname" => files[0]["name"] = json!("a\\b"),
                "pending" => r["retry"] = json!(now() + 3600),
                "hijacked" => tasks[0]["save_path"] = json!("/elsewhere"),
                "download" => r["empty"] = json!(true),
                "progress" => {
                    r["empty"] = json!(true);
                    tasks[0]["state"] = json!("pausedDL");
                }
                "giveup" => {
                    r["attempts"] = json!(4);
                    tasks = json!([]);
                }
                "unconfirmed" => {
                    r["attempts"] = json!(5);
                    delete = true;
                }
                "folder" => {
                    tasks = json!([]);
                    r["files"] = json!({"dir":[]});
                    fs::create_dir(base.join("dir")).unwrap();
                }
                "notdir" => files[0]["name"] = json!("Demo.mkv/child"),
                "aftersymlink" => {
                    tasks = json!([]);
                    r["files"] = json!({"link":[]});
                    std::os::unix::fs::symlink(&file, base.join("link")).unwrap();
                }
                "afterlink" => {
                    tasks = json!([]);
                    r["files"] = json!({"Demo.mkv":[]});
                    fs::hard_link(&file, base.join("link")).unwrap();
                }
                "final_ack" => {
                    r["attempts"] = json!(4);
                    delete = true;
                }
                "gone" => {
                    tasks = json!([]);
                    r["files"] = json!({"gone.mkv":[]});
                }
                _ => unreachable!(),
            }
            cleanup_run(app, &mut st, tasks, files, delete);
            if matches!(case, "hardlink" | "symlink" | "afterlink" | "aftersymlink") {
                fs::remove_file(base.join("link")).unwrap();
            }
            assert!(file.is_file(), "{case}");
            if matches!(case, "giveup" | "unconfirmed" | "gone") {
                assert_eq!(st["_quality"]["cleanup"], json!({}));
            } else {
                assert_ne!(st["_quality"]["cleanup"], json!({}), "{case}");
            }
        }
    });
}

#[test]
fn removes_rejected_metadata_without_deleting_staged_media() {
    with_media(|app, root, _| {
        let mut st = app.read();
        let mut j = json!({"tag":REJECTED});
        st["_upgrades"]["k"] = j.clone();
        cleanup::enqueue(&mut st, "k", true);
        assert!(st["_quality"]["cleanup"].is_null());
        j["_expected"] = json!("a".repeat(40));
        st["_upgrades"]["k"] = j;
        cleanup::enqueue(&mut st, "k", true);
        st["_upgrades"] = json!({});
        let folder = root.join("stage").join(REJECTED);
        fs::create_dir(&folder).unwrap();
        let path = folder.join("other.mkv");
        fs::write(&path, "not in manifest").unwrap();
        let mut t = task(REJECTED, "stoppedDL");
        t["progress"] = json!(0);
        cleanup_run(app, &mut st, json!([t]), json!([]), true);
        st["_quality"]["cleanup"][REJECTED]["retry"] = json!(0);
        cleanup_run(app, &mut st, json!([]), json!([]), false);
        assert!(path.exists());
        assert_eq!(st["_quality"]["cleanup"], json!({}));
    });
}

#[test]
fn catalogue_anime_uses_its_reference_and_keeps_the_anime_mount() {
    with_media(|app, root, mut item| {
        fs::hard_link(root.join("movie/Demo.mkv"), root.join("anime/Demo.mkv")).unwrap();
        fs::remove_file(root.join("series/.media-subscriptions-root")).unwrap();
        merge(
            &mut item,
            json!({"kind":"anime","episode":"2","season":"2"}),
        );
        let mut st = app.read();
        for (reference, season) in [("tmdb:123", 2), ("tvmaze:31396", 2), ("tmdb:456", 0)] {
            item["ref"] = json!(reference);
            item["season"] = json!(season.to_string());
            let (path, _, show) = target(&item).unwrap();
            assert_eq!(path, root.join("anime/Demo.mkv"));
            assert_eq!(show["ref"], reference);
            assert_eq!(show["kind"], "series");
            let title = format!("Demo.S{season:02}E02.2160p");
            let list = json!([
                {"name":title,"infohash":"b".repeat(40),"size":2000},
                {"name":"Demo.S01E02.2160p","infohash":"c".repeat(40)},
                {"name":format!("Demo.S{season:02}E03.2160p"),"infohash":"d".repeat(40)},
                {"name":title,"tmdbId":999,"tvMazeId":999,"infohash":"e".repeat(40)}
            ]);
            with_provider(list, json!([]), || {
                let result = run(app, &mut st, &item, "search", "").unwrap();
                assert_eq!(rows(&result["versions"]).len(), 1, "{result}");
                assert_eq!(result["versions"][0]["title"], title);
            });
        }
        for invalid in ["tmdb:0", "tvmaze:", "other:1", "bangumi:bad"] {
            item["ref"] = json!(invalid);
            assert!(target(&item).is_err());
        }
    });
}

#[test]
fn rewraps_both_directions_without_video_transcoding_and_restores() {
    for (dest, source) in [("mkv", "mp4"), ("mp4", "mkv")] {
        with_media(|app, root, mut item| {
            let name = format!("Demo.{dest}");
            let path = root.join("movie").join(&name);
            if path.exists() {
                fs::remove_file(&path).unwrap();
            }
            video_duration(&path, "128x72", "10");
            let original = fs::read(&path).unwrap();
            item["relative"] = json!(name);
            item["fingerprint"] = json!(fingerprint(&path));
            let folder = root.join("stage/upgrade-1");
            fs::create_dir(&folder).unwrap();
            let incoming = folder.join(format!("Demo.2020.{source}"));
            let sub = root.join("caption.srt");
            fs::write(&sub, "1\n00:00:00,050 --> 00:00:00,300\n你好\n").unwrap();
            assert!(
                Command::new("ffmpeg")
                    .args([
                        "-nostdin",
                        "-v",
                        "error",
                        "-f",
                        "lavfi",
                        "-i",
                        "color=s=256x144:r=5:d=10",
                        "-f",
                        "lavfi",
                        "-i",
                        "anullsrc=r=48000:cl=stereo:d=10",
                        "-i"
                    ])
                    .arg(&sub)
                    .args([
                        "-c:v",
                        "mpeg4",
                        "-c:a",
                        "aac",
                        "-c:s",
                        if source == "mp4" { "mov_text" } else { "ass" },
                        "-metadata:s:s:0",
                        "language=chi"
                    ])
                    .arg(&incoming)
                    .status()
                    .unwrap()
                    .success()
            );
            let mut st = app.read();
            st["live"] = json!(true);
            st["_upgrades"]["k"] = job(&item);
            with_provider(json!([]), json!([task("upgrade-1", "stalledUP")]), || {
                let result = run(app, &mut st, &item, "advance", "").unwrap();
                assert_eq!(result["changed"], true, "{source} -> {dest}: {result}");
            });
            let out = probe(&path).unwrap();
            assert_eq!(out["height"], 144);
            assert_eq!(out["chinese"], true);
            assert_eq!(out["codec"], probe(&incoming).unwrap()["codec"]);
            let raw = fs::read(&path).unwrap();
            if dest == "mkv" {
                assert_eq!(&raw[..4], &[0x1a, 0x45, 0xdf, 0xa3]);
            } else {
                assert_eq!(&raw[4..8], b"ftyp");
            }
            item["fingerprint"] = json!(fingerprint(&path));
            run(app, &mut st, &item, "restore", "upgrade-1").unwrap();
            assert_eq!(fs::read(path).unwrap(), original);
        });
    }
}

const DELIVERED: &str = "af-22222222222222222222222222222222";

fn copied(from: &Path, to: &Path) -> Value {
    fs::write(from, "copy").unwrap();
    fs::copy(from, to).unwrap();
    json!([from, identity(from).unwrap(), to, identity(to).unwrap()])
}

fn publication(app: &Acquisition, root: &Path, stage: &str) -> Value {
    let base = root.join(stage).join(DELIVERED);
    fs::create_dir_all(&base).unwrap();
    let copy = copied(&base.join("film.mkv"), &root.join("series/film.mkv"));
    let mut st = app.read();
    let hash = "a".repeat(40);
    let j = json!({"tag":DELIVERED,"key":"s","state":"完成","kind":"series","n":1,"hash":hash,"_expected":hash,"url":format!("magnet:?xt=urn:btih:{hash}"),"path":copy[2],"_copies":[copy]});
    st["jobs"] = json!({DELIVERED:j});
    st["shows"]["s"] = json!({"kind":"series"});
    st["history"]["s"]["1"] =
        json!({"url":j["url"],"path":copy[2],"identity":&rows(&copy[3])[1..]});
    cleanup::delivered(&mut st, &j);
    st
}

#[test]
fn cleans_completed_seasons_only_with_every_video_and_subtitle_in_the_library() {
    with_media(|app, root, _| {
        let mut st = publication(app, root, "stage");
        let base = root.join("stage").join(DELIVERED);
        let second = copied(&base.join("next.mkv"), &root.join("series/next.mkv"));
        let caption = copied(&base.join("next.srt"), &root.join("series/next.srt"));
        let files = json!([{"name":"film.mkv","size":4},{"name":"next.mkv","size":4},{"name":"next.srt","size":4}]);
        let tasks = json!([task(DELIVERED, "stalledUP")]);
        st["jobs"][DELIVERED]["_pack"] = json!({});
        st["jobs"][DELIVERED]["_episodes"] = json!([1, 2]);
        let mut missing = st.clone();
        cleanup_run(app, &mut missing, tasks.clone(), files.clone(), false);
        let parent = st["jobs"][DELIVERED].clone();
        st["jobs"]["child"] = json!({"_parentTag":DELIVERED,"state":"完成","key":"s","url":parent["url"],"n":2,"path":second[2],"_copies":[caption,second]});
        st["history"]["s"]["2"] =
            json!({"url":parent["url"],"path":second[2],"identity":&rows(&second[3])[1..]});
        for patch in [
            json!({"tag":"changed"}),
            json!({"hash":"wrong"}),
            json!({"_expected":"wrong"}),
            json!({"state":"异常"}),
            json!({"url":"changed"}),
            json!({"path":"wrong"}),
            json!({"_copies":[]}),
        ] {
            let mut changed = st.clone();
            merge(&mut changed["jobs"][DELIVERED], patch);
            cleanup_run(app, &mut changed, tasks.clone(), files.clone(), false);
        }
        for case in [
            "key",
            "receipt",
            "unsafe",
            "foreign",
            "outside",
            "same",
            "source",
            "missing_sub",
            "disk",
            "duplicate",
        ] {
            let mut changed = st.clone();
            let child = &mut changed["jobs"]["child"];
            match case {
                "key" => child["key"] = json!("different"),
                "receipt" => changed["history"]["s"]["2"]["identity"] = json!([]),
                "foreign" => child["_copies"][0][0] = json!(root.join("foreign.srt")),
                "unsafe" => child["_copies"][0][0] = json!(base.join("../file")),
                "outside" => child["_copies"][0][2] = json!(root.join("other.srt")),
                "same" => child["_copies"][0][1] = caption[3].clone(),
                "source" => child["_copies"][0][1] = json!([]),
                "missing_sub" => child["_copies"][0][3] = json!([]),
                "disk" => child["_copies"][1][2] = json!("bad"),
                _ => child["n"] = json!(1),
            }
            cleanup_run(app, &mut changed, tasks.clone(), files.clone(), false);
        }
        let parts = base.join(format!(".{}.parts", "a".repeat(40)));
        fs::write(&parts, "partial").unwrap();
        cleanup_run(app, &mut st, tasks, files, true);
        let mut tampered = st.clone();
        tampered["_quality"]["cleanup"][DELIVERED]["retry"] = json!(0);
        tampered["_quality"]["cleanup"][DELIVERED]["files"]["next.srt"] = json!([]);
        cleanup_run(app, &mut tampered, json!([]), json!([]), false);
        assert!(parts.exists());
        st["_quality"]["cleanup"][DELIVERED]["retry"] = json!(0);
        cleanup_run(app, &mut st, json!([]), json!([]), false);
        assert!(!base.exists());
        assert!(
            root.join("series/film.mkv").exists()
                && root.join("series/next.mkv").exists()
                && root.join("series/next.srt").exists()
        );
        assert_eq!(st["jobs"]["child"]["state"], "完成");
    });
}

#[test]
fn requires_installed_upgrade_and_rollback_file_before_cleaning() {
    with_media(|app, root, item| {
        let mut st = app.read();
        let mut j = job(&item);
        merge(&mut j, json!({"tag":REJECTED,"_expected":"a".repeat(40)}));
        let dest = root.join("movie/Demo.mkv");
        let backup = dest.with_file_name(format!(".quality-{REJECTED}.bak"));
        fs::rename(&dest, &backup).unwrap();
        let base = root.join("stage").join(REJECTED);
        fs::create_dir(&base).unwrap();
        let copy = copied(&base.join("Demo.mkv"), &dest);
        cleanup::published(&mut st, &j, "movie", copy.clone());
        record(
            &mut st,
            "k",
            &j["original"],
            copy[3].clone(),
            REJECTED,
            Some(&j["original"]),
        );
        let files = json!([{"name":"Demo.mkv","size":4}]);
        let tasks = json!([task(REJECTED, "stalledUP")]);
        for key in ["tag", "current", "original"] {
            let mut unsafe_state = st.clone();
            unsafe_state["_revisions"]["k"][0][key] = json!("invalid");
            cleanup_run(app, &mut unsafe_state, tasks.clone(), files.clone(), false);
        }
        fs::rename(&dest, dest.with_file_name("organized.mkv")).unwrap();
        let mut changed = st.clone();
        changed["_quality"]["cleanup"][REJECTED]["copy"][3] = json!([1, 2, 3, 4]);
        changed["_revisions"]["k"][0]["current"] = json!([1, 2, 3, 4]);
        cleanup_run(app, &mut changed, tasks.clone(), files.clone(), false);
        cleanup_run(app, &mut st, tasks, files, true);
        st["_quality"]["cleanup"][REJECTED]["retry"] = json!(0);
        cleanup_run(app, &mut st, json!([]), json!([]), false);
        assert!(!base.exists());
        assert_eq!(identity(&backup).unwrap(), j["original"]);
        assert_eq!(st["_revisions"]["k"][0]["current"], copy[3]);
    });
}

#[test]
fn xunlei_wrapped_file_requires_the_published_source_and_exact_manifest() {
    with_media(|app, root, item| {
        let mut j = job(&item);
        let xl = root.join("xl");
        let base = xl.join(REJECTED);
        let source = base.join("Demo.mkv/Demo.mkv");
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        fs::write(xl.join(".media-subscriptions-root"), "").unwrap();
        let dest = root.join("movie/Demo.mkv");
        let backup = dest.with_file_name(format!(".quality-{REJECTED}.bak"));
        fs::rename(&dest, &backup).unwrap();
        let copy = copied(&source, &dest);
        let mut st = app.read();
        let hash = "a".repeat(40);
        let magnet = format!("magnet:?xt=urn:btih:{hash}");
        merge(
            &mut j,
            json!({"tag":REJECTED,"_expected":hash,"kind":"movie","url":magnet,
            "_selectFeature":{"kind":"movie"},"_xl":{"id":"t","dest":"dir","digest":hash,
            "files":{"Demo.mkv":4},"indices":[0]}}),
        );
        cleanup::published(&mut st, &j, "movie", copy.clone());
        record(
            &mut st,
            "k",
            &j["original"],
            copy[3].clone(),
            REJECTED,
            Some(&j["original"]),
        );
        with_env(
            &[
                ("XUNLEI_STAGE", xl.to_str().unwrap()),
                ("XUNLEI_API_KEY", "test"),
            ],
            || {
                for case in ["size", "name", "multiple", "changed", "extra", "valid"] {
                    let mut trial = st.clone();
                    let receipt = &mut trial["_quality"]["cleanup"][REJECTED];
                    let files = &mut receipt["transfer"]["_xl"]["files"];
                    match case {
                        "size" => files["Demo.mkv"] = json!(5),
                        "name" => *files = json!({"Other.mkv":4}),
                        "multiple" => files["Other.mkv"] = json!(4),
                        "changed" => receipt["copy"][1] = json!([]),
                        "extra" => fs::write(base.join("other"), "keep").unwrap(),
                        _ => {}
                    }
                    let url = magnet.clone();
                    with_http(
                        move |req| match (req.method().as_str(), req.url().path()) {
                            ("GET", "/v1/tasks/t") => reply(
                                json!({"id":"t","destination_id":"dir","status":"complete","url":url}),
                            ),
                            ("DELETE", "/v1/tasks/t") if case == "valid" => {
                                assert_eq!(req.url().query(), Some("delete_files=true"));
                                reply(json!({"operation":{"status":"confirmed"}}))
                            }
                            path => panic!("unexpected request {path:?}"),
                        },
                        || cleanup::tick(app, &Qb::disconnected(), &mut trial).unwrap(),
                    );
                    assert_eq!(
                        trial["_quality"]["cleanup"][REJECTED]["confirmed"] == true,
                        case == "valid"
                    );
                    if case == "extra" {
                        fs::remove_file(base.join("other")).unwrap();
                    }
                }
            },
        );
        assert_eq!(identity(&backup).unwrap(), j["original"]);
        assert_eq!(identity(&dest).unwrap(), copy[3]);
    });
}

#[test]
fn xunlei_cleanup_rechecks_the_task_and_observes_actual_disk_removal() {
    with_media(|app, root, _| {
        let xl = root.join("xl");
        fs::create_dir(&xl).unwrap();
        fs::write(xl.join(".media-subscriptions-root"), "").unwrap();
        let mut st = publication(app, root, "xl");
        let hash = "a".repeat(40);
        let base = xl.join(DELIVERED);
        let qb = Qb::connect(1).unwrap();
        st["jobs"][DELIVERED]["_xl"] = json!({"id":"task","digest":hash,"dest":"folder"});
        with_env(
            &[
                ("XUNLEI_STAGE", xl.to_str().unwrap()),
                ("XUNLEI_API_KEY", "test"),
            ],
            || {
                for case in [
                    "extra", "changed", "empty", "running", "complete", "waiting", "removed",
                ] {
                    let mut trial = st.clone();
                    trial["_quality"]["cleanup"][DELIVERED]["retry"] = json!(0);
                    match case {
                        "extra" => fs::write(base.join("other"), "unrelated").unwrap(),
                        "changed" => trial["jobs"][DELIVERED]["_copies"][0][1] = json!([]),
                        "empty" => trial["jobs"][DELIVERED]["_xl"]["id"] = json!(""),
                        "removed" => {
                            fs::remove_file(base.join("film.mkv")).unwrap();
                            fs::remove_dir(&base).unwrap();
                        }
                        _ => {}
                    }
                    with_http(
                        move |req| match (req.method().as_str(), req.url().path()) {
                            ("GET", "/v1/tasks/task") => reply(
                                json!({"id":"task","destination_id":"folder","status":if case=="running"{"running"}else{"complete"},"url":format!("magnet:?xt=urn:btih:{}","a".repeat(40))}),
                            ),
                            ("DELETE", "/v1/tasks/task")
                                if matches!(case, "complete" | "waiting") =>
                            {
                                assert_eq!(req.url().query(), Some("delete_files=true"));
                                assert_eq!(
                                    req.headers()["Idempotency-Key"],
                                    format!("{DELIVERED}-cleanup")
                                );
                                reply(json!({"operation":{"status":"accepted"}}))
                            }
                            _ => panic!("unexpected request"),
                        },
                        || cleanup::tick(app, &qb, &mut trial).unwrap(),
                    );
                    if case == "extra" {
                        fs::remove_file(base.join("other")).unwrap();
                    }
                    if matches!(case, "complete" | "waiting" | "removed") {
                        st = trial;
                    }
                    assert_eq!(
                        st["_quality"]["cleanup"][DELIVERED].is_null(),
                        case == "removed"
                    );
                }
            },
        );
        assert!(root.join("series/film.mkv").exists());
    });
}

#[test]
fn container_checks_leave_the_download_until_the_output_matches() {
    with_media(|_, root, _| {
        let src = root.join("stage/input.mkv");
        video_duration(&src, "128x72", "10");
        let current = probe(&src).unwrap();
        let mut actual = current.clone();
        actual["subtitleCodecs"] = json!(["ass"]);
        let old = root.join("movie/Demo.mp4");
        let mut recovered = current.clone();
        merge(
            &mut recovered,
            json!({"languages":["jpn"],"_language":"jpn"}),
        );
        let stage = subtitles::stage(
            &old.with_extension("mkv"),
            &src,
            &current,
            &recovered,
            &Value::Null,
            false,
        )
        .unwrap();
        assert_eq!(probe(stage.path()).unwrap()["languages"], json!(["jpn"]));
        let tools = TempDir::new().unwrap();
        tool(
            tools.path(),
            "ffmpeg",
            &format!(
                r#"for arg do last="$arg"; done
/bin/cp '{}' "$last""#,
                src.display()
            ),
        );
        with_env(
            &[(
                "TEST_MEDIA_PATH",
                &format!(
                    "{}:{}",
                    tools.path().display(),
                    std::env::var("PATH").unwrap()
                ),
            )],
            || {
                assert_eq!(
                    subtitles::stage(&old, &src, &current, &actual, &Value::Null, false).err(),
                    Some("封装后字幕轨道数不一致")
                );
                let mut shifted = current.clone();
                shifted["duration"] = json!(12.0);
                shifted["streamDurations"] = json!([12.0, 12.0]);
                assert_eq!(
                    subtitles::stage(&old, &src, &current, &shifted, &Value::Null, false).err(),
                    Some("封装后音视频轨道或时长不一致")
                );
            },
        );
        for extension in ["mov", "ts", "avi", "webm", "unknown"] {
            let target = old.with_extension(extension);
            let _ = subtitles::stage(&target, &src, &current, &actual, &Value::Null, true);
            assert!(src.exists() && !target.exists());
        }
        actual["audioCount"] = json!(95);
        actual["subtitleCodecs"] = json!(["dvd_subtitle"]);
        assert!(subtitles::stage(&old, &src, &current, &actual, &Value::Null, true).is_err());
        let input = root.join("stage/input.mp4");
        video_duration(&input, "128x72", "10");
        let mut actual = probe(&input).unwrap();
        actual["subtitleCodecs"] = json!(["ass"]);
        let _ = subtitles::stage(
            &old.with_extension("mkv"),
            &input,
            &current,
            &actual,
            &Value::Null,
            false,
        );
        assert!(input.exists() && src.exists());
    });
}

#[test]
fn upgrades_poll_the_oldest_due_task_and_pause_only_confirmed_stalls() {
    let mut queue =
        json!({"live":true,"_upgrades":{"a":{},"b":{}},"_quality":{"retry":{"a":10,"b":2}}});
    assert_eq!(plan(&mut queue, &json!({})).unwrap()["itemId"], "b");
    with_media(|app, _, item| {
        for case in [
            "pausedDL",
            "queuedDL",
            "offline",
            "recovered",
            "stall",
            "restart",
            "unconfirmed",
            "async_stop",
            "renewed",
            "speed",
            "missing",
            "initial",
            "changed_after_stop",
            "resumed_after_stop",
            "disabled",
        ] {
            let mut st = app.read();
            st["live"] = json!(true);
            let mut t = task("upgrade-1", "stalledDL");
            t["num_seeds"] = json!(0);
            t["progress"] = json!(0.);
            t["dlspeed"] = json!(0);
            let mut j = job(&item);
            merge(
                &mut j,
                json!({"version":{"title":"Demo 4K"},"_expected":t["hash"],"_watch":{"since":now()-920,"last":now(),"point":recovery::point(&t)}}),
            );
            if matches!(case, "pausedDL" | "queuedDL") {
                t["state"] = json!(case);
            }
            if case == "initial" {
                j["_watch"] = Value::Null;
            }
            if matches!(
                case,
                "renewed" | "changed_after_stop" | "resumed_after_stop"
            ) {
                j["_stopping"] = json!(true);
                if case == "changed_after_stop" {
                    t["completed"] = json!(15);
                }
                if case == "resumed_after_stop" {
                    t["dlspeed"] = json!(10);
                }
            }
            if case == "restart" {
                t["state"] = json!("stoppedDL");
                j["_stopping"] = json!(true);
            }
            st["_upgrades"]["k"] = j;
            let mut calls = 0;
            let result = with_env(
                &[(
                    "QB_STALL_SECONDS",
                    if case == "disabled" { "0" } else { "900" },
                )],
                || {
                    with_http(
                        move |req| match req.url().path() {
                            "/api/v2/torrents/info" => {
                                calls += 1;
                                if calls == 4 && case == "async_stop" {
                                    t["state"] = json!("stoppedDL");
                                }
                                if calls == 2 && case == "missing" {
                                    return reply(json!([]));
                                }
                                if calls == 2 && case == "speed" {
                                    t["dlspeed"] = json!(1);
                                }
                                if calls == 2 && case == "recovered" {
                                    t["downloaded"] = json!(1);
                                }
                                reply(json!([t]))
                            }
                            "/api/v2/transfer/info" => reply(
                                json!({"connection_status": if case=="offline" {"disconnected"}else{"connected"}}),
                            ),
                            "/api/v2/torrents/stop"
                                if matches!(
                                    case,
                                    "stall" | "unconfirmed" | "renewed" | "async_stop"
                                ) =>
                            {
                                if matches!(case, "stall" | "renewed") {
                                    t["state"] = json!("stoppedDL");
                                }
                                reply(json!({}))
                            }
                            path => panic!("unexpected {case} {path}"),
                        },
                        || run(app, &mut st, &item, "advance", "").unwrap(),
                    )
                },
            );
            if matches!(case, "stall" | "restart" | "renewed" | "async_stop") {
                assert_eq!(result["retrying"], true);
                assert!(st["_upgrades"]["k"].is_null());
                assert_eq!(st["_quality"]["switch"]["k"]["count"], 1);
                assert!(st["_quality"]["cleanup"].is_null());
            } else {
                assert_eq!(result["waiting"], true, "{case}");
                assert!(st["_upgrades"]["k"].is_object());
                assert_eq!(
                    st["_upgrades"]["k"]["_stopping"] == true,
                    case == "unconfirmed"
                );
                if !matches!(case, "unconfirmed" | "initial" | "missing") {
                    assert!(st["_upgrades"]["k"]["_watch"].is_null());
                }
            }
        }
    });
}

#[test]
fn failed_verification_retries_another_release_without_counting_the_item_twice() {
    with_media(|app, root, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        st["_quality"]["remaining"] = json!(["k"]);
        with_provider(json!([release(4000)]), json!([]), || {
            run(app, &mut st, &item, "advance", "").unwrap()
        });
        let tag = s(&st["_upgrades"]["k"]["tag"]).to_owned();
        let stage = root.join("stage").join(&tag);
        fs::create_dir(&stage).unwrap();
        video(&stage.join("Demo.2020.mkv"), "96x54");
        let r = with_provider(json!([]), json!([task(&tag, "stalledUP")]), || {
            run(app, &mut st, &item, "advance", "").unwrap()
        });
        assert_eq!(r["retrying"], true);
        assert!(st["_quality"]["checked"].is_null());
        assert!(st["_quality"]["cleanup"][&tag].is_object());
        app.commit(&st).unwrap();
        let mut st: Value = serde_json::from_slice(&fs::read(&app.path).unwrap()).unwrap();
        let mut out = json!({});
        snapshot(&st, &mut out);
        assert_eq!(out["upgrades"][0]["state"], "换源重试");
        assert_eq!(plan(&mut st, &json!({})).unwrap()["itemId"], "k");
        let mut mirror = release(9000);
        mirror["name"] = json!("Demo.2020.2160p.Mirror");
        let mut same = release(8000);
        same["infohash"] = json!("c".repeat(40));
        same["name"] = json!("DEMO 2020 1080P");
        let mut other = release(3000);
        other["infohash"] = json!("b".repeat(40));
        other["name"] = json!("Demo.2020.1080p.Other");
        with_provider(json!([mirror, same, other]), json!([]), || {
            run(app, &mut st, &item, "advance", "").unwrap()
        });
        assert_eq!(st["_upgrades"]["k"]["_expected"], "b".repeat(40));
        let tag = s(&st["_upgrades"]["k"]["tag"]).to_owned();
        let stage = root.join("stage").join(&tag);
        fs::create_dir(&stage).unwrap();
        video(&stage.join("Demo.2020.mkv"), "256x144");
        let mut t = task(&tag, "stalledUP");
        t["hash"] = json!("b".repeat(40));
        let r = with_provider(json!([]), json!([t]), || {
            run(app, &mut st, &item, "advance", "").unwrap()
        });
        assert_eq!(r["changed"], true);
        assert_eq!(st["_quality"]["checked"], 1);
        assert_eq!(st["_quality"]["upgraded"], 1);
        assert!(st["_quality"]["switch"]["k"].is_null());
        assert_eq!(
            st["_quality"]["recent"][0]["version"]["title"],
            other["name"]
        );
    });
}

#[test]
fn retry_budget_and_torrent_identity_survive_new_links_and_manual_checks() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        let hash = torrent_hash(TORRENT).unwrap();
        let mut j = job(&item);
        merge(
            &mut j,
            json!({"_expected":hash,"version":{"title":"Demo 2020 ４Ｋ"}}),
        );
        st["_upgrades"]["k"] = j.clone();
        failover::reject(&mut st, "k", "核验未通过");
        let h = &st["_quality"]["rejected"]["k"];
        assert!(failover::excluded(
            h,
            &j["original"],
            &j["ref"],
            "DEMO.2020.4K",
            ""
        ));
        assert!(!failover::excluded(
            h,
            &json!([]),
            &j["ref"],
            "DEMO 2020 4K",
            &hash
        ));
        assert!(!failover::excluded(
            h,
            &j["original"],
            &json!("other"),
            "",
            &hash
        ));
        j["url"] = json!("https://public.invalid/mirror.torrent");
        j["version"]["title"] = json!("Demo alternate name");
        with_http(
            |req| {
                assert_eq!(req.url().path(), "/mirror.torrent");
                raw(TORRENT)
            },
            || {
                assert_eq!(
                    Qb::connect(1).unwrap().submit_with(
                        &mut |state| app.commit(state),
                        &mut st,
                        "k",
                        j.clone(),
                        &[]
                    ),
                    Err(DUPLICATE)
                );
            },
        );
        for ch in ["b", "c"] {
            j["_expected"] = json!(ch.repeat(40));
            j["version"]["title"] = json!(format!("Demo {ch}"));
            st["_upgrades"]["k"] = j.clone();
            let r = failover::reject(&mut st, "k", "核验未通过");
            if ch == "c" {
                assert!(s(&r["reason"]).contains("已换源两次"));
            }
        }
        assert_eq!(plan(&mut st, &json!({})).unwrap(), json!({}));
        run(app, &mut st, &item, "upgrade", "").unwrap();
        let mut old = release(9000);
        old["infohash"] = json!(hash);
        with_provider(json!([old]), json!([]), || {
            assert_eq!(
                run(app, &mut st, &item, "advance", "").unwrap()["reason"],
                "未找到更优版本"
            );
        });
        assert!(st["_upgrades"]["k"].is_null());
    });
}

#[test]
fn retries_stop_on_stale_bindings_and_exhaustion_and_skip_busy_hashes() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        let mut j = job(&item);
        merge(
            &mut j,
            json!({"_expected":"c".repeat(40),"version":{"title":"私密视频 2160p"}}),
        );
        st["_upgrades"]["k"] = j;
        failover::reject(&mut st, "k", "核验未通过");
        let h = &st["_quality"]["rejected"]["k"];
        assert!(!failover::excluded(
            h,
            &h["original"],
            &h["ref"],
            "私密视频 2160p",
            ""
        ));
        for field in ["original", "ref"] {
            let mut changed = st.clone();
            changed["_quality"]["rejected"]["k"][field] = json!("old");
            assert_eq!(
                run(app, &mut changed, &item, "advance", "").unwrap()["reason"],
                "原文件已变动，停止换源"
            );
        }
        with_http(
            |_| Err("offline"),
            || {
                assert_eq!(
                    run(app, &mut st.clone(), &item, "advance", "").unwrap()["reason"],
                    "核验未通过，换源检索失败"
                );
            },
        );
        with_provider(
            json!([release(4444)]),
            json!([task("other", "stalledDL")]),
            || {
                assert_eq!(
                    run(app, &mut st.clone(), &item, "advance", "").unwrap()["reason"],
                    "核验未通过，没有其他合格版本"
                );
            },
        );
        with_http(
            |req| match req.url().path() {
                "/service/search" => reply(json!({"torrents":[release(4444)]})),
                _ => Err("offline"),
            },
            || {
                assert_eq!(
                    run(app, &mut st.clone(), &item, "advance", "").unwrap()["reason"],
                    "资源检查失败"
                );
            },
        );
        let mut next = release(4000);
        next["name"] = json!("Demo.2020.1080p.Other");
        next["infohash"] = json!("e".repeat(40));
        with_provider(
            json!([release(4444), next]),
            json!([task("other", "stalledDL")]),
            || run(app, &mut st, &item, "advance", "").unwrap(),
        );
        assert_eq!(st["_upgrades"]["k"]["_expected"], "e".repeat(40));
        let tag = s(&st["_upgrades"]["k"]["tag"]).to_owned();
        let mut t = task(&tag, "downloading");
        t["hash"] = json!("e".repeat(40));
        with_provider(json!([]), json!([t]), || {
            assert_eq!(
                run(app, &mut st, &item, "advance", "").unwrap()["waiting"],
                true
            );
            st["_quality"]["manual"]["z"] = json!("Waiting");
            assert_eq!(
                run(app, &mut st, &item, "advance", "").unwrap()["waiting"],
                false
            );
            st["_upgrades"]["second"] = json!({});
            assert_eq!(
                run(app, &mut st, &item, "advance", "").unwrap()["waiting"],
                false
            );
            run(app, &mut st, &item, "cancel", &tag).unwrap();
            assert!(st["_quality"]["switch"]["k"].is_null());
        });
    });
}

#[test]
fn only_a_failed_candidate_can_trigger_automatic_replacement() {
    with_media(|app, root, mut item| {
        let folder = root.join("stage/upgrade-1");
        fs::create_dir(&folder).unwrap();
        let clip = folder.join("Demo.2020.mp4");
        video_duration(&clip, "256x144", "5");
        let path = root.join("movie/Demo.mkv");
        fs::remove_file(&path).unwrap();
        video_duration(&path, "128x72", "5");
        for case in [
            "manual_probe",
            "manual_remux",
            "lost_output",
            "remux",
            "changed_remux",
            "changed_probe",
        ] {
            let tools = TempDir::new().unwrap();
            let search = format!(
                "{}:{}",
                tools.path().display(),
                std::env::var("PATH").unwrap()
            );
            let change = format!("printf x >> '{}'\nexit 1", path.display());
            match case {
                "changed_probe" | "manual_probe" => {
                    let effect = if case == "changed_probe" {
                        &change
                    } else {
                        "exit 1"
                    };
                    tool(
                        tools.path(),
                        "ffprobe",
                        &format!(
                            r#"for arg do last="$arg"; done
case "$last" in *.mp4) {effect};; esac
PATH="${{PATH#*:}}" exec ffprobe "$@""#
                        ),
                    );
                }
                "changed_remux" => tool(tools.path(), "ffmpeg", &change),
                "lost_output" => tool(
                    tools.path(),
                    "ffmpeg",
                    r#"for arg do last="$arg"; done
rm "$last""#,
                ),
                _ => tool(tools.path(), "ffmpeg", "exit 1"),
            }
            item["fingerprint"] = json!(fingerprint(&path));
            let mut j = job(&item);
            merge(
                &mut j,
                json!({"checked":identity(&clip).unwrap(),"_expected":"a".repeat(40),"version":{"title":"Demo 1080p"}}),
            );
            let mut st = app.read();
            st["live"] = json!(true);
            st["_upgrades"]["k"] = j;
            let op = match case {
                "manual_probe" => "inspect",
                "manual_remux" => "replace",
                _ => "advance",
            };
            let r = with_env(&[("TEST_MEDIA_PATH", &search)], || {
                with_provider(json!([]), json!([task("upgrade-1", "stalledUP")]), || {
                    run(app, &mut st, &item, op, "upgrade-1")
                })
            });
            match case {
                "remux" => assert_eq!(r.unwrap()["retrying"], true),
                "lost_output" => assert_eq!(r.unwrap()["waiting"], true),
                "manual_probe" | "manual_remux" => assert!(r.is_err()),
                _ => assert!(r.unwrap()["retrying"].is_null()),
            }
            assert_eq!(
                st["_quality"]["rejected"]["k"].is_object(),
                case == "remux",
                "{case}"
            );
        }
    });
}

#[test]
fn ranks_anime_packs_by_the_verified_episode_and_binds_the_selection() {
    with_media(|app, root, mut item| {
        fs::hard_link(root.join("movie/Demo.mkv"), root.join("anime/Demo.mkv")).unwrap();
        merge(
            &mut item,
            json!({"kind":"anime","ref":"bangumi:123","episode":"1","season":"1"}),
        );
        let first = "[Group] Demo - 01 [WebRip 1080p HEVC-10bit AAC ASSx2].mkv";
        let second = "[Group] Demo - 02 [WebRip 1080p HEVC-10bit AAC ASSx2].mkv";
        let sub = "[Group] Demo - 01 [WebRip 1080p HEVC-10bit AAC ASSx2].chs.ass";
        let torrent = data(&[first, second, sub]);
        let digest = torrent_hash(&torrent).unwrap();
        let rss = r#"<rss xmlns:a="https://anibt.net/xmlns/rss/1.0/"><channel>
          <item><title>Demo [01-02 合集][WebRip 1080p HEVC]</title><a:episode>1</a:episode>
          <a:episodeKey>1-2</a:episodeKey><a:releaseId>rel_Demo</a:releaseId><a:fileSize>3145728</a:fileSize></item>
          <item><title>Demo [01-02 合集]</title><episode>1</episode></item>
          </channel></rss>"#;
        let mut st = app.read();
        st["live"] = json!(true);
        let result = with_http(
            move |req| match req.url().path() {
                "/rss/anime.xml" => raw(rss),
                "/api/torrent/rel_Demo.torrent" => raw(torrent.clone()),
                _ => Err("offline"),
            },
            || run(app, &mut st, &item, "search", "").unwrap(),
        );
        let versions = rows(&result["versions"]);
        assert_eq!(versions.len(), 1);
        let current = json!({"height":1080,"codec":"HEVC","size":1048576});
        assert_eq!(versions[0]["size"], 1048576);
        assert!(best_version(versions, &current).is_none());
        let choice = &versions[0]["choice"];
        let request = json!({"op":"download","choice":choice,"_movie":item});
        with_http(
            |req| match req.url().path() {
                "/api/v2/torrents/info" => reply(json!([])),
                "/api/torrent/rel_Demo.torrent" => raw(TORRENT),
                p => panic!("changed torrent must not be submitted: {p}"),
            },
            || assert_eq!(command(app, &mut st, &request), Err(DUPLICATE)),
        );
        with_http(
            move |req| match req.url().path() {
                "/api/v2/torrents/info" => reply(json!([])),
                "/api/torrent/rel_Demo.torrent" => raw(data(&[first, second, sub])),
                "/api/v2/torrents/add" => raw("Ok."),
                p => panic!("unexpected request: {p}"),
            },
            || command(app, &mut st, &request).unwrap(),
        );
        let feature = st["_upgrades"]["k"]["_selectFeature"]["episodeFile"].clone();
        assert_eq!(feature["digest"], digest);
        let mut job = json!({"url":"public","_expected":digest,"n":1,"_selectFeature":{"kind":"anime","season":1,"episodeFile":feature}});
        let file = |i, name| json!({"file_index":i,"name":name,"size_bytes":1048576});
        let listing = json!({"complete":true,"url":"public","resources":[{"name":"Season","resources":[file(9,second),file(4,first),file(5,sub)]}]});
        assert_eq!(selection::xunlei(&job, &listing), Ok(json!([4, 5])));
        job["_selectFeature"]["kind"] = json!("movie");
        assert_eq!(selection::xunlei(&job, &listing), Err(selection::INVALID));
        job["_selectFeature"]["kind"] = json!("anime");
        for (field, bad) in [
            ("size", json!(3)),
            ("path", json!("elsewhere")),
            ("digest", json!("changed")),
            ("episode", json!(2)),
            ("season", json!(2)),
            ("fileCount", json!(4)),
        ] {
            job["_selectFeature"]["episodeFile"] = feature.clone();
            job["_selectFeature"]["episodeFile"][field] = bad;
            assert_eq!(selection::xunlei(&job, &listing), Err(selection::INVALID));
        }
    });
}

#[test]
fn catalogue_retry_preserves_the_active_transfer_and_counts_only_final_failure() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir);
    let mut st = app.read();
    st["live"] = json!(true);
    st["_quality"]["remaining"] = json!(["k"]);
    st["_upgrades"]["k"] = json!({"tag":"upgrade-1","title":"Demo"});
    let unavailable =
        json!({"op":"defer","itemId":"k","unavailable":true,"reason":"暂时无法核对媒体库"});
    let missing = json!({"op":"defer","itemId":"k","reason":"文件已变动"});
    for count in 1..=3 {
        command(&app, &mut st, &unavailable).unwrap();
        assert_eq!(command(&app, &mut st, &missing).unwrap()["waiting"], true);
        assert_eq!(st["_quality"]["bindRetries"]["k"], count);
        assert_eq!(st["_upgrades"]["k"]["tag"], "upgrade-1");
        assert!(st["_quality"]["recent"].is_null());
        assert!(num(&st["_quality"]["retry"]["k"]) > now());
    }
    assert_eq!(
        command(&app, &mut st, &missing).unwrap()["reason"],
        "文件已变动"
    );
    assert_eq!(st["_quality"]["failed"], 1);
    assert!(st["_quality"]["bindRetries"]["k"].is_null());
    assert!(st["_quality"]["retry"]["k"].is_null());
}

#[test]
fn rejects_ambiguous_or_incomplete_anime_ranges() {
    let release =
        json!({"url":"https://anibt.net/api/torrent/rel_x.torrent","ep":1,"episodeRange":"1-2"});
    let resolve = |files: &[&str], season| {
        let bytes = data(files);
        with_http(
            move |_| raw(bytes.clone()),
            || quality_episode(release.clone(), season, 1).unwrap(),
        )
    };
    let one = "Ocean - 01 [1080p].mkv";
    let two = "Ocean - 02 [1080p].mkv";
    assert!(resolve(&[one, two], 2).is_none());
    assert!(resolve(&["Ocean - 01.mkv", "Ocean - 02.mkv"], 1).is_some());
    assert!(resolve(&["Ocean - 01 extra.mkv", "Ocean - 02.mkv"], 1).is_none());
    assert!(resolve(&["Ocean 2x4 - 01.mkv", "Ocean 2x4 - 02.mkv"], 1).is_none());
    assert_eq!(quality_episode(release.clone(), 1, 3), Ok(None));
    let mut foreign = release.clone();
    foreign["url"] = json!("https://other.invalid/x");
    assert_eq!(quality_episode(foreign, 1, 1), Ok(None));
    assert!(resolve(&[one], 1).is_none());
    for bad in [
        "Ocean - 01 [720p].mkv",
        "Ocean - 03 [1080p].mkv",
        "Other - 02 [1080p].mkv",
        "Ocean S02E02.mkv",
        "Ocean - 02 - 03 [1080p].mkv",
        "Ocean - 02 [1080p].sample.mkv",
        "Ocean - 02 [1080p].ass",
    ] {
        assert!(resolve(&[one, bad], 1).is_none(), "{bad}");
    }
    assert!(resolve(&["Ocean S02E01.mkv", "Ocean S02E02.mkv"], 2).is_some());
    assert!(resolve(&["Ocean S02 - 01.mkv", "Ocean S02 - 02.mkv"], 1).is_none());
    for range in ["1-3", "2-4", "x-y"] {
        let mut other = release.clone();
        other["episodeRange"] = json!(range);
        assert!(
            with_http(|_| raw(TORRENT), || quality_episode(other, 1, 1))
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn higher_resolution_does_not_excuse_size_bitrate_or_lossless_audio_regression() {
    let old = json!({"height":1080,"size":1462,"bitrate":8000,"audio":"jpn FLAC 2 声道"});
    for v in [
        json!({"height":2160,"size":600}),
        json!({"height":2160,"size":1600,"audio":"AAC"}),
    ] {
        assert!(best_version(&[v], &old).is_none());
    }
    let mut new = json!({"height":2160,"size":1600,"bitrate":7900,"audio":"FLAC"});
    assert!(safe(&old, &new, &Value::Null, true).is_err());
    new["bitrate"] = json!(8100);
    assert!(safe(&old, &new, &Value::Null, true).is_ok());
    assert!(best_version(&[new.clone()], &old).is_some());
    let mut bilingual = old.clone();
    bilingual["audioCount"] = json!(2);
    new["audioCount"] = json!(1);
    assert!(safe(&bilingual, &new, &Value::Null, true).is_err());
    new["audio"] = json!("jpn AAC 2 声道");
    assert!(safe(&old, &new, &Value::Null, true).is_err());
}

#[test]
fn monthly_failures_survive_eviction_and_successful_rechecks() {
    let mut st = json!({"live":true,"_quality":{"month":"2026-12","remaining":["a"],"titles":{"a":"Demo"},"errors":{"a":"索引不可用"}}});
    finish(&mut st, "a", "资源检查失败", false);
    finish(&mut st, "a", "已升级", true);
    for n in 0..52 {
        finish(&mut st, &n.to_string(), "已升级", true);
    }
    st["_revisions"]["a"] = json!([{"tag":"revision"}]);
    let mut out = json!({});
    snapshot(&st, &mut out);
    let failures = rows(&out["upgrades"])
        .iter()
        .filter(|j| j["failed"] == true)
        .collect::<Vec<_>>();
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0]["error"], "索引不可用");
    assert_eq!(failures[0]["title"], "Demo");
    assert_eq!(failures[0]["laterState"], "已升级");
    assert_eq!(failures[0]["hasRevision"], true);
    assert_eq!(out["qualityScan"]["failed"], 1);
    plan(&mut st, &json!({"month":"2027-01","ids":[]})).unwrap();
    assert_eq!(st["_quality"]["failures"], json!([]));
}

#[test]
fn quality_downloads_fill_new_slots_immediately_and_honor_a_lower_limit() {
    let mut st = json!({"live":true,"_quality":{"remaining":["a","b","c"],"retry":{"a":now()+20},"later":{"b":true}},"_upgrades":{"a":{"at":now()}}});
    assert_eq!(vacancies(&st["_upgrades"]), 9);
    assert_eq!(plan(&mut st, &json!({})).unwrap()["itemId"], "b");
    st["_upgrades"]["z"] = json!({"at":now()-7200});
    st["_quality"]["retry"]["z"] = json!(now() + 60);
    for (setting, free) in [
        ("0", 0),
        ("1", 0),
        ("2", 0),
        ("3", 1),
        ("99", 14),
        ("bad", 8),
    ] {
        with_env(&[("MYMEDIA_QUALITY_DOWNLOADS", setting)], || {
            assert_eq!(vacancies(&st["_upgrades"]), free);
            assert_eq!(
                plan(&mut st, &json!({})).unwrap()["itemId"],
                if free > 0 { "b" } else { "c" }
            );
            assert_eq!(entries(&st["_upgrades"]).count(), 2);
        });
    }
}

#[test]
fn restart_refreshes_multiple_waiting_candidates_without_starving_new_reviews() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir);
    let mut st = json!({"live":true,"_upgrades":{"old":{"at":now()}},
        "_quality":{"recheck":["r1","r2","r3","new"],"remaining":["old","m1","m2","later"],
        "retry":{"later":now()+60},"manual":{"m1":"A","r1":"B"},
        "later":{"old":true,"r1":true,"r2":true,"r3":true,"m1":true,"m2":true,"later":true}}});
    app.commit(&st).unwrap();
    assert_eq!(waiting(&st), ["r1", "r2", "m1", "r3", "m2"]);
    assert_eq!(
        app.quality_checks(&HashSet::new(), 4, 0),
        ["r1", "r2", "m1", "new"]
    );
    let busy = HashSet::from(["r1".to_owned(), "m1".to_owned()]);
    app.quality_ready
        .lock()
        .unwrap()
        .insert("r3".into(), vec![json!({"until":now()+900})]);
    assert_eq!(app.quality_checks(&busy, 3, 0), ["r2", "m2", "new"]);
    with_env(&[("MYMEDIA_QUALITY_DOWNLOADS", "5")], || {
        assert_eq!(app.quality_checks(&busy, 3, 0), ["r2", "new"]);
    });
    assert_eq!(app.ready_transfer(&st).as_deref(), Some("r3"));
    st["_upgrades"]["r1"] = json!({"at":now()});
    st["_upgrades"]["r2"] = json!({"at":now()});
    assert_eq!(waiting(&st), ["m1", "r3", "m2"]);
    app.commit(&st).unwrap();
    with_env(&[("MYMEDIA_QUALITY_DOWNLOADS", "3")], || {
        assert_eq!(app.quality_checks(&HashSet::new(), 4, 0), ["new"]);
    });
}

#[test]
fn abandoned_upgrade_forgets_only_confirmed_stopped_files_and_expires_stall() {
    with_media(|app, root, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        let tag = REJECTED;
        let mut j = job(&item);
        let hash = "a".repeat(40);
        merge(
            &mut j,
            json!({"tag":tag,"_expected":hash,"at":now()-86500,"version":{"title":"Demo 4K"}}),
        );
        st["_upgrades"]["k"] = j;
        let base = root.join("stage").join(tag);
        fs::create_dir(&base).unwrap();
        fs::write(base.join("part.mkv"), "abc").unwrap();
        fs::write(base.join("keep"), "user").unwrap();
        with_provider(json!([]), json!([task(tag, "downloading")]), || {
            let r = run(app, &mut st, &item, "advance", "").unwrap();
            assert_eq!(r["retrying"], true);
        });
        let history = &mut st["_quality"]["rejected"]["k"];
        let prior = history["original"].clone();
        assert!(failover::excluded(
            history,
            &prior,
            &item["ref"],
            "Demo 4K",
            &hash
        ));
        history["cooldown"][&hash] = json!(now() - 1);
        assert!(!failover::excluded(
            history,
            &prior,
            &item["ref"],
            "Demo 4K",
            &hash
        ));
        let qb = Qb::connect(1).unwrap();
        with_http(
            |req| match req.url().path() {
                "/api/v2/torrents/info" => reply(json!([task(REJECTED, "downloading")])),
                "/api/v2/torrents/stop" => reply(json!({})),
                path => panic!("{path}"),
            },
            || cleanup::tick(app, &qb, &mut st).unwrap(),
        );
        st["_quality"]["cleanup"][tag]["retry"] = json!(0);
        cleanup_run(
            app,
            &mut st,
            json!([task(tag, "stoppedDL")]),
            json!([{"name":"part.mkv","size":10,"priority":1},{"name":"not-started.mkv","size":8,"priority":1}]),
            true,
        );
        assert!(base.join("part.mkv").exists());
        st["_quality"]["cleanup"][tag]["retry"] = json!(0);
        cleanup_run(app, &mut st, json!([]), json!([]), false);
        assert!(!base.join("part.mkv").exists());
        assert!(base.join("keep").exists());
    });
}

#[test]
fn public_anime_upgrade_runs_on_xunlei_without_qb_and_cleans_after_binding_loss() {
    with_media(|app, root, _| {
        let xl = root.join("xl");
        fs::create_dir(&xl).unwrap();
        fs::write(xl.join(".media-subscriptions-root"), "").unwrap();
        let mut st = app.read();
        st["live"] = json!(true);
        let torrent = data(&["Demo - 01.mkv", "Demo - 02.mkv"]);
        let hash = torrent_hash(&torrent).unwrap();
        let magnet = format!("magnet:?xt=urn:btih:{hash}");
        let job = json!({"movieId":"k","kind":"anime","n":1,"title":"Demo","url":format!("https://mikanani.me/Download/20230101/{hash}.torrent"),
            "_selectFeature":{"kind":"anime","season":1,"title":"Demo"},"version":{"title":"Demo 4K","size":1048576}});
        let folder = xl.clone();
        let mut status = "running";
        with_env(
            &[
                ("XUNLEI_STAGE", xl.to_str().unwrap()),
                ("XUNLEI_API_KEY", "key"),
                ("XUNLEI_PRIMARY", "1"),
            ],
            || {
                with_http(
                    move |req| match (req.method().as_str(), req.url().path()) {
                        ("GET", p) if p.starts_with("/Download/") => raw(torrent.clone()),
                        ("GET", "/v1/device") => reply(json!({"logged_in":true,"online":true})),
                        ("GET", "/v1/directories") => reply(
                            json!({"directories":[{"id":"base","display_path":"/downloads","writable":true}]}),
                        ),
                        ("POST", "/v1/directories") => {
                            let b: Value =
                                serde_json::from_slice(req.body().unwrap().as_bytes().unwrap())
                                    .unwrap();
                            fs::create_dir(folder.join(s(&b["name"]))).unwrap();
                            reply(
                                json!({"operation":{"status":"confirmed","result":{"id":"dir","name":b["name"]}}}),
                            )
                        }
                        ("POST", "/v1/resources/resolve") => {
                            let b: Value =
                                serde_json::from_slice(req.body().unwrap().as_bytes().unwrap())
                                    .unwrap();
                            assert_eq!(b["url"], magnet);
                            reply(
                                json!({"complete":true,"url":magnet,"resources":[{"file_index":4,"name":"Demo - 01.mkv","size_bytes":1048576}]}),
                            )
                        }
                        ("POST", "/v1/tasks") => {
                            let b: Value =
                                serde_json::from_slice(req.body().unwrap().as_bytes().unwrap())
                                    .unwrap();
                            assert_eq!(b["file_indices"], json!([4]));
                            assert_eq!(b["url"], magnet);
                            reply(json!({"operation":{"status":"accepted","result":{"id":"t"}}}))
                        }
                        ("GET", "/v1/tasks/t") => reply(
                            json!({"id":"t","destination_id":"dir","url":magnet,"status":status,"progress":42,"speed_bytes_per_second":30}),
                        ),
                        ("POST", "/v1/tasks/t/pause") => {
                            status = "paused";
                            reply(json!({"operation":{"status":"confirmed"}}))
                        }
                        ("DELETE", "/v1/tasks/t") if status == "paused" => {
                            assert_eq!(req.url().query(), Some("delete_files=true"));
                            reply(json!({"operation":{"status":"confirmed"}}))
                        }
                        path => panic!("{path:?}"),
                    },
                    || {
                        let qb = Qb::disconnected();
                        qb.submit_with(&mut |state| app.commit(state), &mut st, "k", job, &[])
                            .unwrap();
                        let j = &mut st["_upgrades"]["k"];
                        let tag = s(&j["tag"]).to_string();
                        assert_eq!(public(j)["downloader"], "迅雷");
                        update(j, &[]).unwrap();
                        assert_eq!(j["progress"], 0.42);
                        command(app, &mut st, &json!({"op":"defer","itemId":"k"})).unwrap();
                        for _ in 0..3 {
                            st["_quality"]["cleanup"][&tag]["retry"] = json!(0);
                            cleanup::tick(app, &qb, &mut st).unwrap();
                        }
                        assert!(st["_quality"]["cleanup"][&tag].is_null());
                    },
                );
            },
        );
    });
}

#[test]
fn imports_only_known_legacy_failures_and_expires_only_the_proven_stall() {
    let mut st = json!({"live":true,"_quality":{"month":"2026-12","failed":316,"recent":[
        {"movieId":"a","tag":"result-a","at":now()-86401,"state":"下载停滞，已暂停该版本","version":{"title":"Demo 4K"}},
        {"movieId":"b","state":"未找到更优版本"},
        {"movieId":"c","state":"核验未通过，保留原版"}],
        "rejected":{"a":{"versions":{"x":"demo4k","y":"demo1080"}}}}});
    for _ in 0..2 {
        plan(&mut st, &json!({})).unwrap();
    }
    let mut out = json!({});
    snapshot(&st, &mut out);
    assert_eq!(out["qualityScan"]["failed"], 316);
    assert_eq!(rows(&out["upgrades"]).len(), 3);
    assert_eq!(rows(&st["_quality"]["failures"]).len(), 2);
    let h = &st["_quality"]["rejected"]["a"];
    assert!(!failover::excluded(
        h,
        &Value::Null,
        &Value::Null,
        "Demo 4K",
        "x"
    ));
    assert!(failover::excluded(
        h,
        &Value::Null,
        &Value::Null,
        "Demo1080",
        "y"
    ));
}

#[test]
fn preserves_prior_attempts_and_ignores_unknown_monthly_outcomes() {
    let mut q = json!({"recent":[
        {"movieId":"a","state":"下载停滞","at":7,"version":{"title":"Demo"}},
        {"movieId":"a","state":"下载停滞","at":8},
        {"movieId":"a","state":"下载停滞","version":{"title":"Demo"}},
        {"movieId":"b","state":"检查失败"},
        {"movieId":"c","state":"资源不可用"},
        {"movieId":"d","state":"任务超时"}],
        "rejected":{"a":{"versions":{"one":"demo","two":"demo"},"attempts":{"one":{"at":3}}}}});
    failover::retain_legacy(&mut q);
    assert_eq!(q["rejected"]["a"]["cooldown"], json!({"two":86407}));
    assert_eq!(rows(&q["failures"]).len(), 6);
    assert!(public(&json!({"_expected":"hash"}))["downloader"].is_null());
    let mut st = json!({"_quality":{"remaining":["x"]}});
    finish(&mut st, "x", "未找到更优版本", false);
    finish(&mut st, "y", "任务失败", false);
    assert!(rows(&st["_quality"]["recent"]).is_empty());
    st["_upgrades"]["z"] = json!({"_stopping":true});
    finish(&mut st, "z", "已暂停", false);
    assert!(num(&st["_quality"]["recent"][0]["stoppedAt"]) > 0);
}

#[test]
fn distinguishes_failed_undersized_and_almost_complete_downloads() {
    with_media(|app, root, item| {
        let initial = identity(&root.join("movie/Demo.mkv")).unwrap();
        for (status, size, at, progress, reason) in [
            ("error", 0, now(), 0.1, "下载失败"),
            ("downloading", 1, now(), 0.1, "核验未通过"),
            ("downloading", 0, 0, 0.1, ""),
            ("downloading", 0, now() - 86500, 0.95, ""),
        ] {
            let mut st = app.read();
            st["live"] = json!(true);
            let mut j = job(&item);
            merge(
                &mut j,
                json!({"tag":REJECTED,"_expected":"a".repeat(40),"at":at,
                "version":{"height":2160,"title":"Demo 4K","size":size}}),
            );
            st["_upgrades"]["k"] = j;
            let mut t = task(REJECTED, status);
            t["progress"] = json!(progress);
            let result = with_provider(json!([]), json!([t]), || {
                run(app, &mut st, &item, "advance", "").unwrap()
            });
            if reason.is_empty() {
                assert_eq!(st["_upgrades"]["k"]["state"], "下载中");
                assert!(st["_quality"]["cleanup"][REJECTED].is_null());
            } else {
                assert!(s(&result["reason"]).starts_with(reason), "{result}");
                assert_eq!(st["_quality"]["cleanup"][REJECTED]["partial"], true);
            }
            assert_eq!(identity(&root.join("movie/Demo.mkv")).unwrap(), initial);
        }
    });
}

#[test]
fn cleans_partial_receipts_when_no_staging_directory_was_created() {
    with_media(|app, _, _| {
        let mut st = pending(app);
        st["_quality"]["cleanup"][REJECTED]["partial"] = json!(true);
        cleanup_run(
            app,
            &mut st,
            json!([task(REJECTED, "pausedDL")]),
            Value::Null,
            true,
        );
        assert_eq!(st["_quality"]["cleanup"][REJECTED]["files"], json!({}));
        st["_quality"]["cleanup"][REJECTED]["retry"] = json!(0);
        cleanup_run(app, &mut st, json!([]), Value::Null, false);
        assert!(st["_quality"]["cleanup"][REJECTED].is_null());
    });
}

#[test]
fn anime_search_keeps_mikan_results_when_anibt_pack_is_offline() {
    with_media(|app, root, mut item| {
        fs::hard_link(root.join("movie/Demo.mkv"), root.join("anime/Demo.mkv")).unwrap();
        merge(
            &mut item,
            json!({"kind":"anime","ref":"bangumi:123","episode":"1","season":"1"}),
        );
        with_http(
            |req| match req.url().path() {
                "/rss/anime.xml" => raw(
                    r#"<rss><channel><item><title>Demo [01-02 合集]</title><episode>1</episode><episodeKey>1-2</episodeKey><torrentUrl>https://anibt.net/api/torrent/rel_Demo.torrent</torrentUrl></item></channel></rss>"#,
                ),
                "/api/torrent/rel_Demo.torrent" => Err("合集下载失败"),
                "/Home/Search" => raw("/Home/Bangumi/1"),
                "/Home/Bangumi/1" => raw("https://bgm.tv/subject/123/"),
                "/RSS/Bangumi" => raw(format!(
                    "<rss><channel><item><title>Demo S01E01 1080p</title><link>https://mikanani.me/Download/2/{}.torrent</link></item></channel></rss>",
                    "a".repeat(40)
                )),
                _ => Err("offline"),
            },
            || {
                let result = run(app, &mut app.read(), &item, "search", "").unwrap();
                assert_eq!(result["versions"][0]["source"], "蜜柑", "{result}");
                assert!(
                    rows(&result["errors"]).contains(&json!("AniBT 合集清单 · 合集下载失败")),
                    "{result}"
                );
            },
        );
    });
}

fn xunlei_upgrade(item: &Value) -> Value {
    let hash = "a".repeat(40);
    let mut j = job(item);
    merge(
        &mut j,
        json!({
            "tag":REJECTED,"kind":"movie","_expected":hash,
            "url":format!("magnet:?xt=urn:btih:{hash}"),
            "_selectFeature":{"kind":"movie"},"version":{"title":"Demo 4K"},
            "_xl":{"id":"t","digest":hash,"dest":"dir","indices":[0]}
        }),
    );
    j
}

#[test]
fn xunlei_upgrade_preserves_uncertain_submissions_and_abandons_known_failures() {
    with_media(|app, _, item| {
        with_env(&[("XUNLEI_API_KEY", "test")], || {
            for case in [
                "pending",
                "failed",
                "confirmed",
                "qb",
                "stale",
                "changed",
                "read",
            ] {
                let mut st = app.read();
                st["live"] = json!(true);
                let mut j = xunlei_upgrade(&item);
                j["verificationRetries"] = json!(3);
                if case == "stale" {
                    j["original"] = json!([]);
                }
                if case == "changed" {
                    j["ref"] = json!("tmdb:2");
                }
                if matches!(case, "pending" | "failed" | "stale" | "changed" | "read") {
                    j["_xl"]["id"] = Value::Null;
                } else if case == "qb" {
                    j["_xl"] = Value::Null;
                    j["state"] = json!("下载中");
                }
                st["_upgrades"]["k"] = j;
                with_http(
                    move |req| match (case, req.url().path()) {
                        ("pending", "/v1/tasks") => Err("timeout"),
                        ("failed" | "stale" | "changed" | "read", "/v1/tasks") => {
                            reply(json!({"operation":{"status":"failed"}}))
                        }
                        ("failed", "/api/v2/torrents/info") => reply(json!([])),
                        ("failed", "/api/v2/torrents/add") => raw("Ok."),
                        ("confirmed", "/v1/tasks/t") | ("qb", "/api/v2/torrents/info") => {
                            Err("offline")
                        }
                        other => panic!("{other:?}"),
                    },
                    || {
                        if case == "read" {
                            assert_eq!(
                                run(app, &mut st, &item, "status", ""),
                                Err(crate::xunlei::FAILED)
                            );
                        } else {
                            run(app, &mut st, &item, "advance", "").unwrap();
                        }
                    },
                );
                if case == "read" {
                    assert_eq!(st["_upgrades"]["k"]["tag"], REJECTED);
                } else if case == "failed" {
                    assert_eq!(public(&st["_upgrades"]["k"])["downloader"], "qBittorrent");
                    assert!(st["_quality"]["switch"]["k"].is_null());
                } else if case == "pending" {
                    assert_eq!(st["_upgrades"]["k"]["state"], "等待迅雷确认");
                    assert_eq!(st["_upgrades"]["k"]["tag"], REJECTED);
                    assert!(num(&st["_quality"]["retry"]["k"]) > now());
                } else {
                    assert!(st["_upgrades"]["k"].is_null());
                }
                assert_eq!(
                    st["_quality"]["cleanup"][REJECTED]["partial"] == true,
                    matches!(case, "confirmed" | "qb")
                );
            }
        });
    });
}

#[test]
fn only_empty_queued_overflow_switches_after_pause_is_confirmed() {
    with_media(|app, root, item| {
        let mount = root.join("xl");
        let dir = mount.join(REJECTED);
        fs::create_dir_all(&dir).unwrap();
        fs::write(mount.join(".media-subscriptions-root"), "").unwrap();
        with_env(
            &[
                ("XUNLEI_STAGE", mount.to_str().unwrap()),
                ("XUNLEI_API_KEY", "test"),
            ],
            || {
                let initial = app.read();
                for case in [
                    "empty",
                    "active",
                    "paused",
                    "partial",
                    "writing",
                    "offline",
                    "late",
                    "duplicate",
                    "recent",
                    "within",
                ] {
                    let mut st = initial.clone();
                    st["live"] = json!(true);
                    st["_upgrades"]["k"] = xunlei_upgrade(&item);
                    if case != "recent" {
                        st["_upgrades"]["k"]["at"] = json!(now() - 120);
                    }
                    let url = st["_upgrades"]["k"]["url"].clone();
                    if case != "within" {
                        for i in 0..5 {
                            st["_upgrades"][i.to_string()] =
                                json!({"_xl":{"id":i},"state":"下载中"});
                        }
                    }
                    let file = dir.join("part.xltd");
                    if case == "writing" {
                        fs::write(&file, "data").unwrap();
                    }
                    let mut status = match case {
                        "active" => "running",
                        "paused" => "paused",
                        _ => "pending",
                    };
                    with_http(
                        move |req| match req.url().path() {
                            "/v1/tasks/t" => reply(
                                json!({"id":"t","destination_id":"dir","url":url,"status":status,"progress":if case=="partial"{10}else{0},"speed_bytes_per_second":0}),
                            ),
                            "/v1/device" => reply(json!({"logged_in":true,"online":true})),
                            "/api/v2/torrents/info" if case == "duplicate" => {
                                reply(json!([task("other", "downloading")]))
                            }
                            "/api/v2/torrents/info" => reply(json!([])),
                            "/api/v2/transfer/info" => reply(
                                json!({"connection_status":if case=="offline"{"disconnected"}else{"connected"}}),
                            ),
                            "/v1/tasks/t/pause" => {
                                assert!(matches!(case, "empty" | "late"));
                                assert_eq!(status, "pending");
                                status = "paused";
                                reply(json!({"operation":{"status":"confirmed"}}))
                            }
                            "/v1/tasks/t/resume" => {
                                assert_eq!(case, "late");
                                status = "running";
                                reply(json!({"operation":{"status":"confirmed"}}))
                            }
                            "/api/v2/torrents/add" => {
                                assert_eq!(case, "empty");
                                assert_eq!(status, "paused");
                                raw("Ok.")
                            }
                            path => panic!("{path}"),
                        },
                        || {
                            run(app, &mut st, &item, "advance", "").unwrap();
                            assert_eq!(st["_upgrades"]["k"]["tag"], REJECTED);
                            if matches!(case, "empty" | "late") {
                                assert_eq!(st["_upgrades"]["k"]["_stopping"], true);
                                if case == "late" {
                                    fs::write(&file, "data").unwrap();
                                }
                                run(app, &mut st, &item, "advance", "").unwrap();
                            }
                            let j = &st["_upgrades"]["k"];
                            if case == "empty" {
                                assert!(j["_xl"].is_null());
                                assert!(s(&j["previousTransfer"]).contains("下载位已满"));
                                assert_eq!(j["_expected"], "a".repeat(40));
                            } else {
                                assert!(j["_xl"].is_object());
                                assert!(j["_stopping"].is_null());
                                assert!(st["_quality"]["cleanup"][REJECTED].is_null());
                            }
                        },
                    );
                    if file.exists() {
                        fs::remove_file(&file).unwrap();
                    }
                }
            },
        );
    });
}

#[test]
fn stalled_xunlei_upgrades_recheck_activity_and_confirm_pause_before_switching() {
    with_media(|app, root, item| {
        let mount = root.join("xl");
        fs::create_dir_all(mount.join(REJECTED)).unwrap();
        fs::write(mount.join(".media-subscriptions-root"), "").unwrap();
        let mut st = app.read();
        st["live"] = json!(true);
        st["_upgrades"]["k"] = xunlei_upgrade(&item);
        let url = st["_upgrades"]["k"]["url"].clone();
        assert_eq!(
            failover::stalled(
                &mut Work::fixture(app),
                &mut st,
                &Qb::disconnected(),
                "k",
                &json!({"state":"downloading","progress":0.3,"dlspeed":42})
            ),
            Ok(false)
        );
        assert!(st["_upgrades"]["k"]["_watch"].is_null());
        let mut status = "running";
        with_env(
            &[
                ("XUNLEI_STAGE", mount.to_str().unwrap()),
                ("XUNLEI_API_KEY", "test"),
            ],
            || {
                with_http(
                    move |req| match req.url().path() {
                        "/v1/tasks/t" => reply(
                            json!({"id":"t","destination_id":"dir","url":url,"status":status,"progress":30,"speed_bytes_per_second":0}),
                        ),
                        "/v1/device" => reply(json!({"logged_in":true,"online":true})),
                        "/v1/tasks/t/pause" => {
                            assert_eq!(status, "running");
                            status = "paused";
                            reply(json!({"operation":{"status":"confirmed"}}))
                        }
                        "/api/v2/torrents/info" => reply(json!([])),
                        "/api/v2/torrents/add" => {
                            assert_eq!(status, "paused");
                            raw("Ok.")
                        }
                        path => panic!("{path}"),
                    },
                    || {
                        run(app, &mut st, &item, "advance", "").unwrap();
                        assert!(st["_upgrades"]["k"]["_watch"].is_object());
                        st["_upgrades"]["k"]["_watch"]["since"] = json!(now() - 1000);
                        fs::write(mount.join(REJECTED).join("working.xltd"), "data").unwrap();
                        run(app, &mut st, &item, "advance", "").unwrap();
                        assert!(num(&st["_upgrades"]["k"]["_watch"]["since"]) > now() - 60);
                        st["_upgrades"]["k"]["_watch"]["since"] = json!(now() - 1000);
                        let result = run(app, &mut st, &item, "advance", "").unwrap();
                        assert_eq!(result["waiting"], true, "{result}");
                        assert!(st["_quality"]["switch"]["k"].is_null());
                        assert_eq!(st["_quality"]["cleanup"][REJECTED]["partial"], true);
                        assert!(app.read()["_upgrades"]["k"]["_stopping"].is_null());
                        assert_eq!(public(&st["_upgrades"]["k"])["downloader"], "qBittorrent");
                    },
                );
            },
        );
    });
}

#[test]
fn xunlei_errors_retry_the_same_upgrade_once_before_changing_releases() {
    with_media(|app, _, item| {
        with_env(&[("XUNLEI_API_KEY", "test")], || {
            for case in [
                "failed",
                "expired",
                "disabled",
                "resumed",
                "writing",
                "offline",
                "duplicate",
                "moving",
                "timeout",
                "pausing",
                "refused",
                "unknown",
                "paused",
            ] {
                let mut st = app.read();
                st["live"] = json!(true);
                st["_quality"] = json!({"remaining":["k"],"switch":{"k":{"count":1}}});
                let mut j = xunlei_upgrade(&item);
                j["at"] = json!(
                    now()
                        - if matches!(case, "timeout" | "pausing") {
                            86401
                        } else {
                            3600
                        }
                );
                if case == "expired" {
                    j["at"] = json!(now() - 48 * 3600 - 1);
                }
                if case == "resumed" {
                    j["_stopping"] = json!(true);
                }
                j["_selectFeature"]["episodeFile"] =
                    json!({"digest":"a".repeat(40),"path":"Show E02.mkv"});
                st["_upgrades"]["k"] = j.clone();
                let url = j["url"].clone();
                let mut paused = case == "paused";
                let mut reads = 0;
                let mut added = false;
                with_http(
                    move |req| match req.url().path() {
                        "/v1/tasks/t" => {
                            reads += 1;
                            let status = if paused {
                                "paused"
                            } else if matches!(case, "timeout" | "pausing")
                                || matches!(case, "moving" | "resumed") && reads > 1
                            {
                                "running"
                            } else {
                                "error"
                            };
                            reply(
                                json!({"id":"t","destination_id":"dir","url":url,"status":status,"params":{"error":"根据版权方要求，无法帮您下载"},"progress":15,"speed_bytes_per_second":if case=="writing"{128}else{0}}),
                            )
                        }
                        "/v1/tasks/t/pause" => {
                            assert!(matches!(case, "timeout" | "pausing"));
                            paused = case == "timeout";
                            reply(json!({"operation":{"status":"confirmed"}}))
                        }
                        "/api/v2/torrents/info" if matches!(case, "offline" | "expired") => {
                            Err("offline")
                        }
                        "/api/v2/torrents/info" if case == "duplicate" => {
                            reply(json!([task("foreign", "downloading")]))
                        }
                        "/api/v2/torrents/info" => reply(json!([])),
                        "/api/v2/torrents/add" => {
                            assert!(
                                !added
                                    && matches!(case, "failed" | "timeout" | "refused" | "unknown")
                            );
                            added = true;
                            let body = std::str::from_utf8(req.body().unwrap().as_bytes().unwrap())
                                .unwrap();
                            assert!(
                                body.contains(&"a".repeat(40))
                                    && body.contains("stopCondition=MetadataReceived")
                            );
                            assert!(!body.contains(REJECTED));
                            match case {
                                "refused" => raw("Fails."),
                                "unknown" => Err("timeout"),
                                _ => raw("Ok."),
                            }
                        }
                        path => panic!("{path}"),
                    },
                    || {
                        if case == "disabled" {
                            with_env(&[("QB_URL", "")], || {
                                run(app, &mut st, &item, "advance", "").unwrap()
                            });
                        } else {
                            run(app, &mut st, &item, "advance", "").unwrap();
                        }
                        let next = &st["_upgrades"]["k"];
                        if case == "failed" {
                            assert_eq!(
                                public(next)["previousTransfer"],
                                "迅雷 · 根据版权方要求，无法帮您下载"
                            );
                        }
                        if case == "disabled" {
                            assert_eq!(
                                st["_quality"]["switch"]["k"]["transferDetail"],
                                "迅雷 · 根据版权方要求，无法帮您下载"
                            );
                        }
                        match case {
                            "duplicate" | "refused" | "disabled" | "expired" => {
                                assert!(next.is_null());
                                assert_eq!(st["_quality"]["switch"]["k"]["count"], 2);
                            }
                            "offline" | "moving" | "pausing" | "paused" | "resumed" | "writing" => {
                                assert_eq!(next["tag"], REJECTED);
                                assert!(st["_quality"]["cleanup"][REJECTED].is_null());
                                assert!(num(&st["_quality"]["retry"]["k"]) > now());
                            }
                            _ => {
                                assert_eq!(next["url"], j["url"]);
                                assert_eq!(next["_selectFeature"], j["_selectFeature"]);
                                assert_eq!(next["progress"], 0);
                                assert!(next["_xl"].is_null());
                                assert_ne!(next["tag"], REJECTED);
                                assert_eq!(st["_quality"]["switch"]["k"]["count"], 1);
                                assert!(st["_quality"]["rejected"]["k"].is_null());
                                assert_eq!(
                                    st["_quality"]["cleanup"][REJECTED]["transfer"]["_xl"]["id"],
                                    "t"
                                );
                                let mut restarted = app.read();
                                assert_eq!(restarted["_upgrades"]["k"], *next);
                                run(app, &mut restarted, &item, "advance", "").unwrap();
                                assert_eq!(restarted["_upgrades"]["k"]["tag"], next["tag"]);
                            }
                        }
                    },
                );
            }
        });
    });
}

#[test]
fn permits_only_bounded_mp4_timestamp_repairs_and_classifies_mux_errors() {
    for (raw, lang) in [
        ("", "und"),
        ("und", "und"),
        ("ja", "jpn"),
        ("JA-jp", "jpn"),
        ("zh_Hans", "zho"),
        ("CHI", "zho"),
        ("zho", "zho"),
        ("chs", "zho"),
        ("cht", "zho"),
        ("en", "eng"),
        ("eng", "eng"),
        ("ko", "kor"),
        ("kor", "kor"),
        ("de", "deu"),
        ("ger", "deu"),
        ("deu", "deu"),
        ("fr", "fra"),
        ("fre", "fra"),
        ("fra", "fra"),
        ("yue", "yue"),
    ] {
        assert_eq!(crate::delivery::audio_language(raw), lang);
    }
    let d = TempDir::new().unwrap();
    let file = d.path().join("ffmpeg");
    let cmd = Command::new(&file);
    let equal = "[vost#0:0/copy @ x] Non-monotonic DTS; previous: 0, current: 0;";
    let overlap = "[sost#0:1/mov_text @ x] Non-monotonic DTS; previous: 123, current: 100;";
    for (msg, kind) in [
        ("No space left on device", "磁盘空间不足"),
        ("Permission denied", "暂时无法读写"),
        ("[sost#0:0] Non-monotonic DTS", "字幕时间戳"),
        (
            "Non-monotonic DTS; previous: 10, current: 1;",
            "音视频时间戳",
        ),
        (
            "Non-monotonic DTS; previous: 9999999999999999999999, current: 1;",
            "音视频时间戳",
        ),
        ("Subtitle conversion failed", "字幕转换"),
        ("[sost#0:0] failed", "字幕转换"),
        ("Could not find tag", "不支持源编码"),
        ("not supported in container", "不支持源编码"),
        ("other", "目标容器"),
    ] {
        tool(d.path(), "ffmpeg", &format!("echo '{msg}' >&2; exit 234"));
        assert!(subtitles::remux(&cmd, "mp4").unwrap_err().contains(kind));
    }
    for (retry, exit, ok) in [
        (equal, 0, true),
        (overlap, 0, true),
        ("bad", 0, false),
        ("[error]", 0, false),
        ("failed", 1, false),
    ] {
        tool(
            d.path(),
            "ffmpeg",
            &format!(
                r#"case "$*" in *-xerror*) echo '{equal}' >&2; exit 234;; esac
echo '{retry}' >&2; exit {exit}"#
            ),
        );
        assert_eq!(subtitles::remux(&cmd, "mov").is_ok(), ok);
        assert!(subtitles::remux(&cmd, "matroska").is_err());
    }
}

#[test]
fn replays_no_match_without_changing_monthly_counters_and_remembers_the_reason() {
    let mut st = json!({"live":true,"_quality":{"month":"2026-12","recheck":["x","y"],"recheckTotal":2,"explanation":{"x":"匹配 2 个版本，预估码率提升不足"},"titles":{"x":"Demo"},"checked":8,"failed":1,"remaining":[],"later":{"y":true}}});
    assert_eq!(plan(&mut st, &json!({})).unwrap()["itemId"], "x");
    finish(&mut st, "x", "未找到更优版本", false);
    let q = &st["_quality"];
    assert_eq!(q["checked"], 8);
    assert_eq!(q["failed"], 1);
    assert_eq!(q["unchanged"]["x"]["detail"], q["recent"][0]["comparison"]);
    assert!(q["recent"][0]["comparison"].is_string());
    assert_eq!(q["recheck"], json!(["y"]));
    let mut out = json!({});
    snapshot(&st, &mut out);
    assert_eq!(out["qualityScan"]["recheckPending"], 1);
    assert_eq!(out["qualityScan"]["recheckRemaining"], 1);
    finish(&mut st, "x", "已升级", true);
    assert!(st["_quality"]["unchanged"]["x"].is_null());
}

#[test]
fn mapped_anime_combines_a_local_episode_with_the_original_series_number() {
    with_media(|app, root, mut item| {
        fs::hard_link(root.join("movie/Demo.mkv"), root.join("anime/Demo.mkv")).unwrap();
        merge(
            &mut item,
            json!({"kind":"anime","ref":"tmdb:123525","season":"2","episode":"22","qualityTitle":"Demo sequel","qualityOriginal":"続編","qualityNumber":10,"qualityBgm":363569}),
        );
        let rss = r#"<rss><channel><item><title>Demo sequel - 10 [1080p AVC]</title><episode>10</episode><link>https://anibt.net/api/torrent/rel_a.torrent</link></item><item><title>Demo sequel - 22 [1080p AVC]</title><episode>22</episode></item></channel></rss>"#;
        with_http(
            move |req| match req.url().path() {
                "/rss/anime.xml" => {
                    assert!(req.url().query().unwrap().contains("363569"));
                    raw(rss)
                }
                "/v0/subjects/363569" => reply(json!({"id":363569,"type":2})),
                "/service/search" => reply(
                    json!({"torrents":[{"name":"Demo S02E22 1080p","infohash":"a".repeat(40)}]}),
                ),
                _ => Err("offline"),
            },
            || {
                let mut st = app.read();
                let result = run(app, &mut st, &item, "search", "").unwrap();
                let versions = rows(&result["versions"]);
                assert_eq!(versions.len(), 2, "{result}");
                assert_eq!(versions[0]["source"], "AniBT");
                assert_eq!(versions[0]["title"], "Demo sequel - 10 [1080p AVC]");
                let cache = app.choices.lock().unwrap();
                assert_eq!(cache[s(&versions[0]["choice"])]["linked"], true);
                assert_eq!(cache[s(&versions[1]["choice"])]["linked"], false);
            },
        );
    });
}

#[test]
fn codec_change_needs_a_second_signal_and_can_never_lower_measured_bitrate() {
    let old = json!({"height":1080,"width":1920,"duration":120,"bitrate":100,"codec":"H264","depth":"yuv420p"});
    let mut new = old.clone();
    new["codec"] = json!("HEVC");
    let job = json!({"version":{"medium":"WEB-DL"}});
    assert!(safe(&old, &new, &job, true).is_err());
    new["bitrate"] = json!(115);
    assert!(safe(&old, &new, &job, true).is_ok());
    new["bitrate"] = json!(100);
    new["depth"] = json!("10 bit");
    assert!(safe(&old, &new, &job, true).is_ok());
    new["bitrate"] = json!(99);
    assert!(safe(&old, &new, &job, true).is_err());
}

#[test]
fn mikan_ranges_require_matching_digest_and_a_complete_episode_map() {
    let bytes = data(&["Show S02E01.mkv", "Show S02E02.mkv"]);
    let hash = torrent_hash(&bytes).unwrap();
    let test = |h: &str| {
        let rss = format!(
            r#"<rss><channel><item><title>Show [01-02 Fin][1080p]</title><enclosure url="https://mikanani.me/Download/20260101/{h}.torrent" length="8000000000"/></item></channel></rss>"#
        );
        let release = mymedia_subscriptions::feeds::parse(rss.as_bytes())
            .unwrap()
            .remove(0);
        let payload = bytes.clone();
        with_http(
            move |_| raw(payload.clone()),
            || quality_episode(release, 2, 2).unwrap(),
        )
    };
    assert_eq!(test(&hash).unwrap()["size"], 1048576);
    assert!(test(&"a".repeat(40)).is_none());
}

#[test]
fn replay_exposes_qualified_files_and_suppresses_stale_no_match_rows() {
    let st = json!({"_quality":{"recheck":["x","y","z","a"],"later":{"y":true,"z":true,"a":true},"titles":{"y":"Y","z":"Z","a":"A"},"manual":{"a":"A"},"recent":[{"movieId":"x","title":"X","state":"未找到更优版本"},{"movieId":"y","title":"Y","state":"未找到更优版本"}]}});
    let mut out = json!({});
    snapshot(&st, &mut out);
    let jobs = rows(&out["upgrades"]);
    assert_eq!(jobs.len(), 4);
    for id in ["x", "y", "z", "a"] {
        let matches = jobs
            .iter()
            .filter(|v| v["movieId"] == id)
            .collect::<Vec<_>>();
        assert_eq!(matches.len(), 1);
        assert_eq!(
            matches[0]["state"],
            if id == "x" {
                "等待复查"
            } else {
                "等待下载位"
            }
        );
        assert_eq!(matches[0]["title"], id.to_uppercase());
    }
}

#[test]
fn downloader_checkpoints_keep_concurrent_reviews_and_reserve_before_add() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        st["_quality"]["remaining"] = json!(["k", "other"]);
        app.commit(&st).unwrap();
        with_provider(json!([release(4000)]), json!([]), || {
            app.check_quality(&item).unwrap()
        });
        let owner = app.clone();
        let request = json!({"op":"advance","transfers":true,"_movie":item});
        let duplicate = request.clone();
        with_http(
            move |req| {
                assert!(owner.writer.try_lock().is_ok());
                assert!(owner.command("quality", &duplicate).is_err());
                match req.url().path() {
                    "/api/v2/torrents/info" => {
                        owner.command("quality",&json!({"op":"upgrade","_movie":{"itemId":"queued","title":"queued"}})).unwrap();
                        reply(json!([]))
                    }
                    "/api/v2/torrents/add" => {
                        let saved: Value =
                            serde_json::from_slice(&fs::read(&owner.path).unwrap()).unwrap();
                        assert_eq!(saved["_upgrades"]["k"]["state"], "提交中");
                        assert_eq!(saved["_quality"]["manual"]["queued"], "queued");
                        owner
                            .command(
                                "quality",
                                &json!({"op":"defer","review":true,"itemId":"other","busy":true}),
                            )
                            .unwrap();
                        raw("Ok.")
                    }
                    path => panic!("unexpected {path}"),
                }
            },
            || assert_eq!(app.command("quality", &request).unwrap()["waiting"], true),
        );
        let saved = app.read();
        assert_eq!(saved["_upgrades"]["k"]["state"], "等待下载器确认");
        assert!(num(&saved["_quality"]["retry"]["other"]) > now());
        assert_eq!(saved["_quality"]["manual"]["queued"], "queued");
    });
}

#[test]
fn ordinary_subscription_writes_preserve_new_review_results_and_reject_duplicate_hashes() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        st["_quality"]["remaining"] = json!(["k"]);
        app.commit(&st).unwrap();
        let _guard = app.subscriptions.lock().unwrap();
        with_provider(json!([]), json!([]), || app.check_quality(&item).unwrap());
        st["interval"] = json!(30);
        app.save_subscriptions(&st).unwrap();
        let mut updated = app.read();
        assert_eq!(updated["_quality"]["checked"], 1);
        assert_eq!(updated["interval"], 30);
        updated["_upgrades"]["u"] = json!({"_expected":"a".repeat(40)});
        app.commit(&updated).unwrap();
        st["jobs"]["pending"] = json!({"_expected":"a".repeat(40)});
        assert_eq!(app.save_subscriptions(&st), Err(DUPLICATE));
        assert_eq!(app.read(), updated);
    });
}

#[test]
fn probing_and_remux_leave_the_writer_free_and_recheck_cancellation_before_install() {
    for mode in ["publish", "cancel", "pause"] {
        with_media(|app, root, mut item| {
            let dir = root.join("stage").join(REJECTED);
            fs::create_dir(&dir).unwrap();
            let clip = dir.join("Demo.2020.mp4");
            video_duration(&clip, "640x360", "5");
            let path = root.join("movie/Demo.mkv");
            fs::remove_file(&path).unwrap();
            video_duration(&path, "128x72", "5");
            item["fingerprint"] = json!(fingerprint(&path));
            let original = fs::read(&path).unwrap();
            let mut j = job(&item);
            merge(
                &mut j,
                json!({"tag":REJECTED,"_expected":"a".repeat(40),"version":{"title":"Demo 1080p"}}),
            );
            let mut st = app.read();
            st["live"] = json!(true);
            st["_upgrades"]["k"] = j;
            st["_quality"]["remaining"] = json!(["k", "other"]);
            app.commit(&st).unwrap();
            let tools = TempDir::new().unwrap();
            let search = format!(
                "{}:{}",
                tools.path().display(),
                std::env::var("PATH").unwrap()
            );
            for name in ["ffprobe", "ffmpeg"] {
                tool(
                    tools.path(),
                    name,
                    &format!(
                        r#"
p='{}/{name}'
touch "$p.entered"
i=0
while [ ! -f "$p.resume" ]; do
  i=$((i+1))
  [ "$i" -lt 500 ] || exit 1
  sleep .01
done
PATH="${{PATH#*:}}" exec {name} "$@""#,
                        tools.path().display()
                    ),
                );
            }
            let result = thread::scope(|scope| {
                let worker=scope.spawn(|| {
                    for name in ["ffprobe","ffmpeg"] {
                        let start=Instant::now();
                        while !tools.path().join(format!("{name}.entered")).exists() {
                            assert!(start.elapsed()<Duration::from_secs(7),"did not reach {name}");
                            thread::sleep(Duration::from_millis(5));
                        }
                        assert!(app.writer.try_lock().is_ok(),"{name} held the writer");
                        if name=="ffprobe" {
                            app.command("quality",&json!({"op":"upgrade","_movie":{"itemId":"review","title":"concurrent"}})).unwrap();
                        } else {
                            app.command("quality",&json!({"op":"defer","review":true,"itemId":"other","busy":true})).unwrap();
                            if mode=="cancel" {
                                app.command("quality",&json!({"op":"cancel","tag":REJECTED,"_movie":item})).unwrap();
                            } else if mode=="pause" {
                                app.command("pause",&json!({})).unwrap();
                            }
                        }
                        fs::write(tools.path().join(format!("{name}.resume")), "").unwrap();
                    }
                });
                let result = with_env(&[("TEST_MEDIA_PATH", &search)], || {
                    with_provider(json!([]), json!([task(REJECTED, "stalledUP")]), || {
                        app.command(
                            "quality",
                            &json!({"op":"advance","transfers":true,"_movie":item}),
                        )
                    })
                });
                worker.join().unwrap();
                result
            });
            let saved = app.read();
            assert_eq!(saved["_quality"]["manual"]["review"], "concurrent");
            assert!(num(&saved["_quality"]["retry"]["other"]) > now());
            if mode == "publish" {
                assert_eq!(result.unwrap()["changed"], true);
                assert_eq!(saved["_quality"]["upgraded"], 1);
                assert_ne!(fs::read(&path).unwrap(), original);
            } else {
                assert!(result.is_err());
                assert_eq!(fs::read(&path).unwrap(), original);
                assert!(saved["_revisions"]["k"].is_null());
                assert_eq!(saved["_upgrades"]["k"].is_null(), mode == "cancel");
            }
        });
    }
}

#[test]
fn ten_upgrades_can_download_together_and_a_vacancy_refills_without_an_age_gate() {
    with_media(|app, root, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        let ids = ["a", "b", "c", "d", "e", "1", "2", "3", "4", "5", "f"];
        st["_quality"]["recheck"] = json!(ids);
        app.commit(&st).unwrap();
        let mut items = vec![];
        for id in ids {
            let mut movie = item.clone();
            let file = root.join(format!("movie/{id}.mkv"));
            fs::copy(root.join("movie/Demo.mkv"), &file).unwrap();
            movie["itemId"] = json!(id);
            movie["relative"] = json!(format!("{id}.mkv"));
            movie["fingerprint"] = json!(fingerprint(&file));
            let mut version = release(4000);
            version["infohash"] = json!(id.repeat(40));
            with_provider(json!([version]), json!([]), || {
                app.check_quality(&movie).unwrap()
            });
            items.push(movie);
        }
        let plan = json!({"op":"plan","transfers":true});
        for movie in items.iter().take(10) {
            assert_eq!(
                app.command("quality", &plan).unwrap()["itemId"],
                movie["itemId"]
            );
            let req = json!({"op":"advance","transfers":true,"_movie":movie});
            with_provider(json!([]), json!([]), || {
                assert_eq!(app.command("quality", &req).unwrap()["waiting"], true)
            });
            let mut current = app.read();
            current["_quality"]["retry"][s(&movie["itemId"])] = json!(now() + 30);
            app.commit(&current).unwrap();
        }
        let full = app.read();
        assert_eq!(entries(&full["_upgrades"]).count(), 10);
        assert!(app.command("quality", &plan).unwrap()["itemId"].is_null());
        assert_eq!(
            app.command(
                "quality",
                &json!({"op":"advance","transfers":true,"_movie":items[10]})
            )
            .unwrap(),
            json!({})
        );
        assert!(app.read()["_upgrades"]["f"].is_null());
        let mut saved = app.read();
        finish(&mut saved, "a", "已升级", true);
        app.commit(&saved).unwrap();
        assert_eq!(app.command("quality", &plan).unwrap()["itemId"], "f");
        with_provider(json!([]), json!([]), || {
            app.command(
                "quality",
                &json!({"op":"advance","transfers":true,"_movie":items[10]}),
            )
            .unwrap()
        });
        let latest = app.read();
        assert_eq!(entries(&latest["_upgrades"]).count(), 10);
        assert_eq!(latest["_upgrades"]["f"]["_expected"], "f".repeat(40));
        assert_eq!(latest["_upgrades"]["b"], full["_upgrades"]["b"]);
    });
}

#[test]
fn concurrent_space_pressure_defers_instead_of_discarding_a_qualified_release() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        st["_quality"]["recheck"] = json!(["k"]);
        st["_upgrades"]["large"] = json!({"version":{"size":20_u64<<30}});
        app.commit(&st).unwrap();
        with_provider(json!([release(4000)]), json!([]), || {
            app.check_quality(&item).unwrap()
        });
        let result = app
            .command(
                "quality",
                &json!({"op":"advance","transfers":true,"_movie":item}),
            )
            .unwrap();
        assert_eq!(result["waiting"], true);
        let saved = app.read();
        assert_eq!(saved["_quality"]["later"]["k"], true);
        assert!(num(&saved["_quality"]["retry"]["k"]) > now());
        assert!(saved["_upgrades"]["k"].is_null());
        assert!(saved["_quality"]["failures"].is_null());
    });
}

#[test]
fn releases_shared_by_active_upgrades_stay_queued_without_a_duplicate_request() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        st["_quality"]["recheck"] = json!(["k"]);
        st["_upgrades"]["first"] = json!({"_expected":"a".repeat(40),"state":"下载中"});
        app.commit(&st).unwrap();
        with_provider(json!([release(4000)]), json!([]), || {
            app.check_quality(&item).unwrap()
        });
        with_http(
            |req| {
                assert_eq!(req.url().path(), "/api/v2/torrents/info");
                reply(json!([]))
            },
            || {
                let r = app
                    .command(
                        "quality",
                        &json!({"op":"advance","transfers":true,"_movie":item}),
                    )
                    .unwrap();
                assert_eq!(r["waiting"], true);
            },
        );
        let saved = app.read();
        assert_eq!(saved["_quality"]["later"]["k"], true);
        assert!(num(&saved["_quality"]["retry"]["k"]) > now());
        assert_eq!(saved["_quality"]["recheck"], json!(["k"]));
        assert!(saved["_upgrades"]["k"].is_null());
        assert_eq!(saved["_upgrades"]["first"], st["_upgrades"]["first"]);
    });
}

#[test]
fn split_seasons_require_one_unambiguous_verified_episode() {
    let mut item = json!({"season":"3","episode":"9","qualityNumber":59,"qualitySeason":1,"qualityLocal":true});
    assert_eq!(
        linked_target(&item, &json!({"episodeRange":"51-66","ep":51})),
        Some((1, 59))
    );
    assert_eq!(
        linked_target(&item, &json!({"episodeRange":"9-16","ep":9})),
        Some((3, 9))
    );
    assert_eq!(
        linked_target(&item, &json!({"title":"Re S03E09","ep":9})),
        Some((3, 9))
    );
    for r in [
        json!({"ep":9,"title":"Re S02E09"}),
        json!({"ep":9,"title":"Re S03E10"}),
        json!({"episodeRange":"1-66"}),
        json!({"ep":10}),
    ] {
        assert_eq!(linked_target(&item, &r), None);
    }
    item["qualityLocal"] = json!(false);
    assert_eq!(linked_target(&item, &json!({"ep":9})), None);
}
#[test]
fn partial_checks_preserve_warnings_and_total_outages_remain_failures() {
    let errors = vec!["来源请求超时".to_owned()];
    assert_eq!(
        checked_sources(&[], errors.clone(), String::new()).0,
        errors
    );
    let (remaining, detail) =
        checked_sources(&[json!({"height":720})], errors, "分辨率偏低".to_owned());
    assert!(
        remaining.is_empty() && detail.contains("来源请求超时") && detail.contains("分辨率偏低")
    );
}

#[test]
fn compares_each_av_stream_independently_of_subtitle_end_times() {
    assert_eq!(
        stream_duration(&json!({"duration":"N/A","tags":{"DURATION":"00:23:24.125000000"}})),
        Some(1404.125)
    );
    assert_eq!(
        stream_duration(&json!({"duration":"0","tags":{"DURATION":"00:61:24.125"}})),
        None
    );
    assert_eq!(stream_duration(&json!({"duration":"NaN"})), None);
    let before = json!({"duration":1406.38,"streamDurations":[1403.987,1404.041]});
    let mut after = json!({"duration":1404.5,"streamDurations":[1403.987,1404.0407]});
    assert!(subtitles::same_timing(&before, &after));
    after["streamDurations"][0] = json!(1403.1);
    assert!(!subtitles::same_timing(&before, &after));
    after["streamDurations"] = Value::Null;
    assert!(!subtitles::same_timing(&before, &after));
}
#[test]
fn accepts_silent_subtitle_retry_but_rejects_a_new_backward_jump() {
    let d = TempDir::new().unwrap();
    let cmd = Command::new(d.path().join("ffmpeg"));
    for (retry, ok) in [
        ("", true),
        (
            "[sost#0:0/mov_text @ x] Non-monotonic DTS; previous: 100, current: 1;",
            false,
        ),
        ("[error]", false),
    ] {
        tool(
            d.path(),
            "ffmpeg",
            &format!(
                r#"case "$*" in *-xerror*) echo '[sost#0:2/mov_text @ x] Non-monotonic DTS; previous: 1, current: 1;' >&2; exit 234;; esac
echo '{retry}' >&2; exit 0"#
            ),
        );
        assert_eq!(subtitles::remux(&cmd, "mp4").is_ok(), ok);
    }
}

#[test]
fn quality_transfer_thresholds_and_low_rate_samples_are_bounded() {
    let mut t = json!({"progress":0.0,"num_seeds":0,"downloaded":100,"state":"stalledDL"});
    assert_eq!(failover::stall_window(&t, 900), 180);
    t["progress"] = json!(0.4);
    assert_eq!(failover::stall_window(&t, 900), 300);
    assert_eq!(failover::stall_window(&t, 30), 30);
    assert_eq!(failover::stall_window(&t, 0), 0);
    let mut j = json!({});
    for i in 0..=3 {
        t["downloaded"] = json!(i * 1000);
        t["dlspeed"] = json!(0);
        assert_eq!(failover::slow_due(&mut j, &t, 1000 + 100 * i), i == 3);
    }
    t["downloaded"] = json!(100_000_000);
    assert!(!failover::slow_due(&mut j, &t, 1310));
    assert!(!failover::slow_due(&mut j, &t, 2300));
}

#[test]
fn anime_priority_rejects_external_paused_ambiguous_and_over_budget_transfers() {
    with_env(
        &[("DOWNLOAD_CONCURRENCY", "1"), ("QB_STAGE", "/stage")],
        || {
            let tag = format!("upgrade-{}", "a".repeat(32));
            let t = task(&tag, "downloading");
            let base = json!({"_upgrades":{"k":{"tag":tag,"movieId":"k","_expected":t["hash"]}}});
            let eligible = |st: &Value, t: &Value| {
                super::yield_candidate(st, std::slice::from_ref(t)).is_some()
            };
            assert!(eligible(&base, &t));
            for edit in [
                json!({"state":"完成"}),
                json!({"_expected":null,"hash":t["hash"]}),
                json!({"_manual":true}),
                json!({"_stopping":true}),
                json!({"_resuming":true}),
                json!({"_xl":{}}),
                json!({"_parkedUntil":now()}),
                json!({"movieId":"other"}),
                json!({"_expected":"b".repeat(40)}),
            ] {
                let mut st = base.clone();
                merge(&mut st["_upgrades"]["k"], edit);
                assert!(!eligible(&st, &t));
            }
            for edit in [
                json!({"save_path":"/unrelated"}),
                json!({"tags":"other"}),
                json!({"force_start":true}),
                json!({"state":"forcedDL"}),
                json!({"state":"pausedDL"}),
                json!({"state":"stoppedDL"}),
                json!({"progress":1}),
            ] {
                let mut changed = t.clone();
                merge(&mut changed, edit);
                assert!(!eligible(&base, &changed));
            }
            assert!(super::yield_candidate(&base, &[t.clone(), t.clone()]).is_none());
            assert!(
                super::yield_candidate(&base, &[t.clone(), task("external", "queuedDL")]).is_none()
            );
            for job in [
                json!({"state":"下载中"}),
                json!({"state":"取消","at":now()}),
            ] {
                let mut st = base.clone();
                st["jobs"]["other"] = job;
                assert!(!eligible(&st, &t));
            }
        },
    );
}

#[test]
fn anime_priority_refuses_duplicates_and_inactive_schedulers_before_pausing() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir);
    let pending = json!({"_expected":"a".repeat(40)});
    with_env(&[("QB_URL", "http://localhost:8080")], || {
        let qb = Qb::connect(5).unwrap();
        let check = |tasks| with_provider(json!([]), tasks, || make_room(&app, &qb, &pending));
        let mut st = app.read();
        st["live"] = json!(false);
        app.commit(&st).unwrap();
        assert_eq!(check(json!([])), Err(WAIT_FOR_SLOT));
        st["live"] = json!(true);
        app.commit(&st).unwrap();
        assert_eq!(
            check(json!([task("external", "downloading")])),
            Err(DUPLICATE)
        );
        st["_upgrades"]["k"] = pending.clone();
        app.commit(&st).unwrap();
        assert_eq!(check(json!([])), Err(DUPLICATE));
        app.shutdown();
        assert_eq!(check(json!([])), Err(WAIT_FOR_SLOT));
        assert_eq!(app.read(), st);
    });
}

#[test]
fn anime_priority_rechecks_ownership_before_and_after_pausing() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir);
    let config = [
        ("DOWNLOAD_CONCURRENCY", "1"),
        ("QB_URL", "http://localhost:8080"),
        ("QB_STAGE", "/stage"),
    ];
    let tag = format!("upgrade-{}", "a".repeat(32));
    let running = task(&tag, "downloading");
    let pending = json!({"_expected":"b".repeat(40)});
    let mut initial = app.read();
    initial["live"] = json!(true);
    initial["_upgrades"]["k"] = json!({"tag":tag,"movieId":"k","_expected":running["hash"]});
    let submit = || {
        with_env(&config, || {
            make_room(&app, &Qb::connect(5).unwrap(), &pending)
        })
    };

    for pause_scheduler in [false, true] {
        app.commit(&initial).unwrap();
        let mut changed = initial.clone();
        if pause_scheduler {
            changed["live"] = json!(false);
        } else {
            changed["_upgrades"]["k"]["_manual"] = json!(true);
        }
        thread::scope(|scope| {
            let guard = app.writer.lock().unwrap();
            let original = app.revision();
            let readers = Arc::strong_count(&original);
            let worker = scope.spawn(|| with_provider(json!([]), json!([running]), submit));
            // Hold the writer until make_room has taken its own copy of the revision.
            let deadline = Instant::now() + Duration::from_secs(5);
            while Arc::strong_count(&original) == readers {
                assert!(!worker.is_finished() && Instant::now() < deadline);
                thread::yield_now();
            }
            app.commit(&changed).unwrap();
            drop(guard);
            assert_eq!(worker.join().unwrap(), Err(WAIT_FOR_SLOT));
        });
        assert_eq!(app.read(), changed);
    }

    for (field, value) in [("tag", json!("replacement")), ("_resuming", json!(false))] {
        app.commit(&initial).unwrap();
        let owner = app.clone();
        let mut current = running.clone();
        let expected = value.clone();
        with_http(
            move |req| match req.url().path() {
                "/api/v2/torrents/info" => reply(json!([current])),
                "/api/v2/torrents/stop" => {
                    let _writer = owner.writer.try_lock().unwrap();
                    let mut changed = owner.read();
                    assert_eq!(changed["_upgrades"]["k"]["_resuming"], true);
                    changed["_upgrades"]["k"][field] = value.clone();
                    owner.commit(&changed).unwrap();
                    current["state"] = json!("stoppedDL");
                    raw("Ok.")
                }
                other => panic!("{other}"),
            },
            || assert_eq!(submit(), Err(WAIT_FOR_SLOT)),
        );
        let saved = app.read();
        assert!(saved["_upgrades"]["k"]["_parkedUntil"].is_null());
        assert_eq!(saved["_upgrades"]["k"][field], expected);
    }
}

#[test]
fn anime_priority_resumes_the_exact_receipt_when_the_episode_is_delivered() {
    with_media(|app, _, item| {
        with_env(&[("DOWNLOAD_CONCURRENCY", "1")], || {
            let mut st = app.read();
            st["live"] = json!(true);
            st["shows"]["s"] = json!({"kind":"anime","enabled":true});
            st["status"]["s"] = json!({"gaps":[1],"decisions":[]});
            let mut j = job(&item);
            let paused = task("upgrade-1", "stoppedDL");
            merge(
                &mut j,
                json!({"_expected":paused["hash"],"_resuming":true,"_parkedUntil":now()}),
            );
            st["_upgrades"]["k"] = j;
            let plan = json!({"op":"plan","transfers":true});
            app.commit(&st).unwrap();
            assert_eq!(super::execute(app, &plan).unwrap()["itemId"], "k");
            st["jobs"]["new"] = json!({"key":"s","n":1,"state":"等待下载器确认","at":now()});
            app.commit(&st).unwrap();
            assert_eq!(super::execute(app, &plan).unwrap(), json!({}));
            let advance = json!({"op":"advance","transfers":true,"_movie":item});
            let late = paused.clone();
            st["_upgrades"]["k"]
                .as_object_mut()
                .unwrap()
                .remove("_parkedUntil");
            app.commit(&st).unwrap();
            with_http(
                move |req| {
                    assert_eq!(req.url().path(), "/api/v2/torrents/info");
                    reply(json!([late]))
                },
                || assert_eq!(super::execute(app, &advance).unwrap()["waiting"], true),
            );
            st = app.read();
            assert!(st["_upgrades"]["k"]["_parkedUntil"].is_number());
            st["_quality"]["retry"]["k"] = json!(0);
            st["jobs"]["new"]["state"] = json!("完成");
            app.commit(&st).unwrap();
            assert_eq!(super::execute(app, &plan).unwrap()["itemId"], "k");
            let owner = app.clone();
            with_http(
                move |req| match req.url().path() {
                    "/api/v2/torrents/info" => reply(json!([paused])),
                    "/api/v2/torrents/start" => {
                        let saved = owner.read();
                        assert!(saved["_upgrades"]["k"]["_parkedUntil"].is_null());
                        assert_eq!(saved["_upgrades"]["k"]["tag"], "upgrade-1");
                        let body =
                            std::str::from_utf8(req.body().unwrap().as_bytes().unwrap()).unwrap();
                        assert!(body.contains(&format!("hashes={}", "a".repeat(40))));
                        raw("Ok.")
                    }
                    other => panic!("{other}"),
                },
                || assert_eq!(super::execute(app, &advance).unwrap()["waiting"], true),
            );
            let saved = app.read();
            assert!(saved["_upgrades"]["k"]["_parkedUntil"].is_null());
            assert!(saved["_quality"]["cleanup"].is_null());
            assert!(saved["_quality"]["rejected"].is_null());
            assert_eq!(saved["_upgrades"]["k"]["_resuming"], true);
            with_provider(json!([]), json!([task("upgrade-1", "downloading")]), || {
                super::execute(app, &advance).unwrap();
            });
            let active = app.read();
            assert!(active["_upgrades"]["k"]["_resuming"].is_null());
            assert_eq!(active["_upgrades"]["k"]["state"], "下载中");
        })
    });
}

#[test]
fn confirmed_partial_pause_frees_one_slot_and_resumes_only_the_original() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        let mut t = task("upgrade-1", "stalledDL");
        t["dlspeed"] = json!(0);
        t["downloaded"] = json!(3000);
        t["num_seeds"] = json!(1);
        let mut j = job(&item);
        merge(
            &mut j,
            json!({"_expected":t["hash"],"_watch":{"since":now()-301,"last":now(),"point":recovery::point(&t)}}),
        );
        st["_upgrades"]["k"] = j;
        let mut paused = t.clone();
        paused["state"] = json!("stoppedDL");
        with_http(
            move |req| match req.url().path() {
                "/api/v2/torrents/info" => reply(json!([t])),
                "/api/v2/transfer/info" => reply(json!({"connection_status":"connected"})),
                "/api/v2/torrents/stop" => {
                    t["state"] = json!("stoppedDL");
                    reply(json!({}))
                }
                other => panic!("{other}"),
            },
            || run(app, &mut st, &item, "advance", "").unwrap(),
        );
        assert_eq!(vacancies(&st["_upgrades"]), 10);
        assert!(st["_upgrades"]["k"]["_parkedUntil"].is_number());
        assert!(st["_quality"]["cleanup"].is_null());
        assert!(plan(&mut st, &json!({"transfers":true})).unwrap()["itemId"].is_null());
        st["_upgrades"]["k"]["_parkedUntil"] = json!(now() - 1);
        st["_quality"]["retry"]["k"] = json!(0);
        assert_eq!(
            plan(&mut st, &json!({"transfers":true})).unwrap()["itemId"],
            "k"
        );
        with_http(
            move |req| match req.url().path() {
                "/api/v2/torrents/info" => reply(json!([paused])),
                "/api/v2/torrents/start" => reply(json!({})),
                other => panic!("{other}"),
            },
            || run(app, &mut st, &item, "advance", "").unwrap(),
        );
        assert_eq!(vacancies(&st["_upgrades"]), 9);
        assert_eq!(st["_upgrades"]["k"]["_resuming"], true);
        assert_eq!(st["_upgrades"]["k"]["tag"], "upgrade-1");
    });
}

#[test]
fn manual_retry_reconsiders_previous_failures_only_until_the_next_result() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        st["_quality"] = json!({"failures":[{"movieId":"k","state":"核验未通过，时长"}],
            "later":{"k":true},"retry":{"k":now()+100},
            "rejected":{"k":{"original":1,"ref":2,"versions":{"a":"old","b":"new","c":"other"},
            "attempts":{"a":{"at":1,"reason":"核验未通过，时长"},"b":{"at":1,"reason":"下载停滞"},"c":{"at":1,"reason":"下载失败"}}}}});
        let excluded = |st: &Value, hash: &str| {
            failover::excluded(
                &st["_quality"]["rejected"]["k"],
                &json!(1),
                &json!(2),
                "",
                hash,
            )
        };
        assert!(excluded(&st, "a"));
        run(app, &mut st, &item, "upgrade", "").unwrap();
        assert!(!excluded(&st, "a") && !excluded(&st, "b") && excluded(&st, "c"));
        assert!(st["_quality"]["later"]["k"].is_null() && st["_quality"]["retry"]["k"].is_null());
        st["_quality"]["rejected"]["k"]["attempts"]["a"]["at"] = json!(now());
        assert!(excluded(&st, "a"));
        finish(&mut st, "k", "未找到更优版本", false);
        assert!(excluded(&st, "b"));
        assert_eq!(rows(&st["_quality"]["failures"]).len(), 1);
    });
}

#[test]
fn audio_evidence_requires_extra_matches_and_a_verified_ending() {
    let dir = TempDir::new().unwrap();
    let old = Path::new("original");
    let src = Path::new("candidate");
    let current = json!({"languages":["jpn"],"duration":1004.});
    let source = json!({"languages":["und"],"duration":1030.});
    fs::write(dir.path().join("audio"), [1_u8; 16000]).unwrap();
    with_env(&[("TEST_MEDIA_PATH", dir.path().to_str().unwrap())], || {
        for (miss, lang, extended) in [
            ("none", true, true),
            ("500", true, false),
            ("500|300", false, false),
            ("994", true, false),
        ] {
            tool(
                dir.path(),
                "ffmpeg",
                &format!(
                    r#"if [ "${{10}}" = candidate ]; then case "$8" in {miss}) exit 0;; esac; fi
/bin/cat '{}'"#,
                    dir.path().join("audio").display()
                ),
            );
            let mut actual = source.clone();
            subtitles::recover_language(old, src, &current, &mut actual);
            assert_eq!(actual["_language"] == "jpn", lang, "{miss}");
            subtitles::verify_extension(old, src, &current, &mut actual);
            assert_eq!(actual["_verifiedExtension"] == true, extended, "{miss}");
        }
        for len in [950., 1140.] {
            let mut actual = json!({"duration":len});
            subtitles::verify_extension(old, src, &current, &mut actual);
            assert!(actual["_verifiedExtension"].is_null());
        }
    });
}

#[test]
fn transfer_plan_prioritizes_stop_acknowledgements_while_another_writer_is_busy() {
    let dir = TempDir::new().unwrap();
    let app = service(&dir);
    let mut st = json!({"live":true,"_upgrades":{"older":{},"pause":{"_stopping":true}},"_quality":{"retry":{"older":1,"pause":2}}});
    app.commit(&st).unwrap();
    let guard = app.writer.lock().unwrap();
    assert_eq!(
        super::execute(&app, &json!({"op":"plan","transfers":true})).unwrap()["itemId"],
        "pause"
    );
    drop(guard);
    assert_eq!(public(&st["_upgrades"]["pause"])["state"], "等待暂停确认");
    failover::park(&mut st, "pause");
    st["_upgrades"]["pause"]["state"] = json!("下载中");
    assert_eq!(
        public(&st["_upgrades"]["pause"])["state"],
        "已暂停，保留进度"
    );
    assert_eq!(
        plan(&mut st, &json!({"transfers":true})).unwrap()["itemId"],
        "older"
    );
}

#[test]
fn swarm_evidence_is_scoped_to_the_torrent_and_fades_with_time() {
    let hash = "a".repeat(40);
    let magnet = json!({"url":format!("magnet:?xt=urn:btih:{hash}")});
    let mikan = json!({"url":format!("https://mikanani.me/Download/20261231/{hash}.torrent")});
    for hint in [magnet, mikan, json!({"episodeFile":{"digest":hash}})] {
        assert_eq!(
            failover::Availability::digest(&hint).as_deref(),
            Some(hash.as_str())
        );
    }
    assert!(
        failover::Availability::digest(
            &json!({"url":format!("https://elsewhere.invalid/{hash}.torrent")})
        )
        .is_none()
    );
    let mut st = json!({});
    let t = now();
    st["_quality"]["rejected"]["other"]["attempts"][&hash] =
        json!({"at":t,"reason":"下载停滞，已暂停该版本"});
    let fresh = failover::Availability::for_work(&st, "k", t, &Value::Null);
    let blank = Value::Null;
    assert_eq!(fresh.rank(&blank, &blank, &hash), 0);
    assert_eq!(fresh.rank(&blank, &blank, ""), 1);
    assert_eq!(fresh.rank(&blank, &json!({"seeders":3}), "b"), 2);
    assert_eq!(
        failover::Availability::for_work(&st, "k", t + 86400, &Value::Null)
            .rank(&blank, &blank, &hash),
        1
    );
    failover::confirmed(&mut st["_quality"], &json!({"_expected":"b".repeat(40)}));
    assert_eq!(
        failover::Availability::for_work(&st, "k", now(), &Value::Null).rank(
            &blank,
            &blank,
            &"b".repeat(40)
        ),
        2
    );
    let current = json!({"height":720,"duration":60});
    let choices = [
        json!({"height":2160,"_activity":0}),
        json!({"height":1080,"_activity":1}),
        json!({"height":1080,"_activity":2}),
        json!({"height":2160,"seeders":0}),
    ];
    assert_eq!(best_version(&choices, &current).unwrap()["_activity"], 2);
    let zero = describe(
        &json!({"title":"Demo 1080p","seeders":"0"}),
        &current,
        "Demo",
    );
    assert_eq!(zero["seeders"], 0);
}

#[test]
fn early_stall_needs_a_confirmed_empty_swarm_and_an_online_downloader() {
    let mut t = json!({"progress":0.,"num_seeds":0,"state":"stalledDL","availability":0.0});
    assert_eq!(failover::stall_window(&t, 900), 90);
    assert_eq!(failover::stall_window(&t, 30), 30);
    t["availability"] = json!(-1);
    assert_eq!(failover::stall_window(&t, 900), 180);
    t["availability"] = json!(0.5);
    assert_eq!(failover::stall_window(&t, 900), 180);
    t["num_seeds"] = json!(1);
    assert_eq!(failover::stall_window(&t, 900), 300);
}

#[test]
fn bursts_do_not_mask_persistent_low_goodput_or_evict_a_healthy_job() {
    let mut job = json!({});
    let mut task =
        json!({"state":"downloading","progress":0.1,"downloaded":0,"completed":0,"dlspeed":10});
    for i in 0..=5 {
        task["downloaded"] = json!(i * 10_000_000);
        task["completed"] = json!(i * 20000);
        task["dlspeed"] = json!(if i == 3 { 200_000 } else { 25 });
        assert_eq!(failover::slow_due(&mut job, &task, 1000 + i * 60), i == 5);
    }
    task["completed"] = json!(20_000_000);
    assert!(!failover::slow_due(&mut job, &task, 1305));
    task["progress"] = json!(0.97);
    assert!(!failover::slow_due(&mut job, &task, 1310));
    assert!(job["_slowWatch"].is_null());
    let mut xl = json!({"_xl":{"id":"x"},"version":{"size":500_000_000}});
    let data = json!({"state":"downloading","progress":0.2,"dlspeed":10});
    for i in 0..=10 {
        assert_eq!(failover::slow_due(&mut xl, &data, 1000 + i * 60), i == 10);
    }
    let mut coarse = json!({"_xl":{"id":"x"},"version":{"size":5_000_000_000_i64}});
    for i in 0..=10 {
        assert!(!failover::slow_due(&mut coarse, &data, 1000 + i * 60));
    }
}

#[test]
fn slow_transfer_parks_before_switching_and_keeps_a_resumable_fallback() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        st["_quality"]["later"]["next"] = json!(true);
        let mut t = task("upgrade-1", "downloading");
        merge(
            &mut t,
            json!({"dlspeed":120,"downloaded":45000,"completed":32000,"progress":0.03}),
        );
        let mut j = job(&item);
        merge(
            &mut j,
            json!({"_expected":t["hash"],"_slowWatch":{"kind":"completed","since":now()-350,"last":now(),"bytes":20000}}),
        );
        st["_upgrades"]["k"] = j;
        with_http(
            move |req| match req.url().path() {
                "/api/v2/torrents/info" => reply(json!([t])),
                "/api/v2/transfer/info" => reply(json!({"connection_status":"connected"})),
                "/api/v2/torrents/stop" => {
                    t["state"] = json!("stoppedDL");
                    reply(json!({}))
                }
                other => panic!("{other}"),
            },
            || run(app, &mut st, &item, "advance", "").unwrap(),
        );
        assert!(st["_upgrades"]["k"].is_null());
        assert_eq!(st["_quality"]["standby"]["k"]["progress"], 0.03);
        assert!(st["_quality"]["manual"]["k"].is_string());
        assert!(st["_quality"]["cleanup"].is_null());
        let hash = s(&st["_quality"]["standby"]["k"]["_expected"]);
        assert_eq!(
            failover::Availability::for_work(&st, "k", now(), &Value::Null).rank(
                &Value::Null,
                &Value::Null,
                hash
            ),
            -1
        );
        let mut recovered = st.clone();
        super::unmatched(&mut recovered, "k", vec![], "none".into());
        assert_eq!(recovered["_upgrades"]["k"]["tag"], "upgrade-1");
        assert!(recovered["_upgrades"]["k"]["_parkedUntil"].is_number());
        assert!(recovered["_quality"]["standby"]["k"].is_null());
        assert_eq!(vacancies(&recovered["_upgrades"]), 10);
        assert!(recovered["_quality"]["cleanup"].is_null());
        recovered["_upgrades"]["k"]["progress"] = json!(0.98);
        assert!(!failover::seek_alternate(&mut recovered, "k"));
    });
}

#[test]
fn slow_xunlei_handoff_keeps_the_partial_until_the_qb_result_is_verified() {
    with_media(|app, root, item| {
        let mount = root.join("xl");
        fs::create_dir_all(mount.join(REJECTED)).unwrap();
        fs::write(mount.join(".media-subscriptions-root"), "").unwrap();
        let mut st = app.read();
        st["live"] = json!(true);
        st["_quality"]["later"]["waiting"] = json!(true);
        let mut j = xunlei_upgrade(&item);
        j["version"]["size"] = json!(500_000_000);
        j["_slowWatch"] =
            json!({"kind":"percent","since":now()-620,"last":now(),"bytes":100_000_000});
        let url = j["url"].clone();
        st["_upgrades"]["k"] = j;
        let mut status = "running";
        with_env(
            &[
                ("XUNLEI_STAGE", mount.to_str().unwrap()),
                ("XUNLEI_API_KEY", "test"),
            ],
            || {
                with_http(
                    move |req| match req.url().path() {
                        "/v1/tasks/t" => reply(
                            json!({"id":"t","destination_id":"dir","url":url,"status":status,"progress":20,"speed_bytes_per_second":if status=="running" {45} else {0}}),
                        ),
                        "/v1/device" => reply(json!({"logged_in":true,"online":true})),
                        "/v1/tasks/t/pause" => {
                            status = "paused";
                            reply(json!({"operation":{"status":"confirmed"}}))
                        }
                        "/api/v2/torrents/info" => reply(json!([])),
                        "/api/v2/transfer/info" => reply(json!({"connection_status":"connected"})),
                        "/api/v2/torrents/add" => {
                            assert_eq!(status, "paused");
                            raw("Ok.")
                        }
                        other => panic!("{other}"),
                    },
                    || run(app, &mut st, &item, "advance", "").unwrap(),
                );
            },
        );
        assert_eq!(public(&st["_upgrades"]["k"])["downloader"], "qBittorrent");
        assert_eq!(st["_quality"]["standby"]["k"]["tag"], REJECTED);
        assert!(st["_quality"]["cleanup"][REJECTED].is_null());
        let mut failed = st.clone();
        finish(&mut failed, "k", "下载失败", false);
        assert_eq!(failed["_upgrades"]["k"]["tag"], REJECTED);
        assert_eq!(failed["_upgrades"]["k"]["progress"], 0.2);
        assert_eq!(vacancies(&failed["_upgrades"]), 10);
        finish(&mut st, "k", "已升级", true);
        assert!(st["_quality"]["standby"]["k"].is_null());
        assert_eq!(st["_quality"]["cleanup"][REJECTED]["partial"], true);
    });
}

#[test]
fn retry_cools_the_same_swarm_across_episodes_but_not_an_entire_group() {
    let t = now();
    let a = "a".repeat(40);
    let b = "b".repeat(40);
    let mut st = json!({"live":true,"_quality":{"manual":{"k":"Show"}}});
    for (id, hash, title) in [
        ("one", &a, "[Group] Show - 01 [1080p]"),
        ("two", &b, "[Group] Show - 02 [1080p]"),
    ] {
        let h = &mut st["_quality"]["rejected"][id];
        h["ref"] = json!("series:1");
        h["retrySince"] = json!(t);
        h["attempts"][hash] = json!({"at":t-5,"reason":"下载停滞，已暂停该版本"});
        h["versions"][hash] = json!(title);
    }
    let v = json!({"title":"[Group] Show - 03 [1080p]"});
    let same = json!("series:1");
    let empty = Value::Null;
    let availability = failover::Availability::for_work(&st, "k", t, &same);
    assert_eq!(availability.rank(&empty, &v, ""), 0);
    assert_eq!(
        availability.rank(&empty, &json!({"title":"[Group] Other - 03 [1080p]"}), ""),
        1
    );
    assert_eq!(
        failover::Availability::for_work(&st, "k", t, &json!("series:2")).rank(&empty, &v, ""),
        1
    );
    assert_eq!(availability.retry_at(&a), t + 3595);
    assert!(failover::cooling(&st, &a, t + 3594));
    assert!(!failover::cooling(&st, &a, t + 3595));
    assert!(!failover::cooling(&st, "another", t));
    st["_upgrades"]["live"] = json!({"ref":same,"speed":65536,"progress":0.5,"version":v});
    let active = failover::Availability::for_work(&st, "k", t, &same);
    assert_eq!(active.rank(&empty, &v, ""), 2);
    assert_eq!(active.rank(&empty, &v, &a), 0);
    st["_quality"]["available"][&a] = json!(t - 1);
    assert!(!failover::cooling(&st, &a, t));
    assert_eq!(
        failover::Availability::for_work(&st, "k", t, &same).retry_at(&a),
        0
    );
    super::cool(&mut st, "k", t + 3595);
    assert!(waiting(&st).is_empty());
    let mut out = json!({});
    snapshot(&st, &mut out);
    assert!(
        rows(&out["upgrades"])
            .iter()
            .any(|j| j["movieId"] == "k" && j["state"] == failover::COOLING)
    );
    st["_quality"]["retry"]["k"] = json!(t - 1);
    assert_eq!(waiting(&st), ["k"]);
}

#[test]
fn empty_swarm_trial_needs_zero_bytes_a_backlog_and_positive_evidence() {
    let t = json!({"state":"stalledDL","availability":0.,"num_seeds":0,"downloaded":0,"completed":0,"progress":0.0});
    assert_eq!(failover::window_for(&t, 900, true), 45);
    assert_eq!(failover::window_for(&t, 900, false), 90);
    assert_eq!(failover::window_for(&t, 0, true), 0);
    assert_eq!(failover::window_for(&t, 20, true), 20);
    for (field, n) in [
        ("num_seeds", 1),
        ("availability", -1),
        ("downloaded", 1),
        ("completed", 1),
    ] {
        let mut changed = t.clone();
        changed[field] = json!(n);
        assert!(failover::window_for(&changed, 900, true) >= 90);
        changed[field] = Value::Null;
        assert!(failover::window_for(&changed, 900, true) >= 90);
    }
    let first = json!({"at":999,"progress":0.,"speed":0});
    assert_eq!(failover::next_poll(&first, 1000), 1005);
    let due = json!({"_watch":{"since":960,"window":45}});
    assert_eq!(failover::next_poll(&due, 1000), 1005);
    let mut jobs = json!({"old":{},"new":first,"urgent":due});
    let q = json!({"retry":{"old":1,"new":1000,"urgent":1005}});
    assert_eq!(super::due_job(&jobs, &q, 0, 1000), Some("new"));
    jobs["new"]["speed"] = json!(50);
    assert_eq!(super::due_job(&jobs, &q, 0, 1005), Some("urgent"));
    jobs["old"]["_stopping"] = json!(true);
    assert_eq!(super::due_job(&jobs, &q, 0, 1005), Some("old"));
}

#[test]
fn empty_trial_rechecks_swarm_and_acknowledges_stop_before_reuse() {
    with_media(|app, _, item| {
        for case in ["empty", "seed", "byte", "late", "lost", "offline"] {
            let mut st = app.read();
            st["live"] = json!(true);
            st["_quality"]["later"]["waiting"] = json!(true);
            let mut t = task("upgrade-1", "stalledDL");
            merge(
                &mut t,
                json!({"availability":0.,"num_seeds":0,"dlspeed":0,"progress":0.0,"downloaded":0,"completed":0}),
            );
            let mut j = job(&item);
            merge(
                &mut j,
                json!({"version":{"title":"Show 1080p"},"_expected":t["hash"],"_watch":{"since":now()-46,"last":now()-4,"window":45,"point":recovery::point(&t)}}),
            );
            if case == "late" {
                j["_stopping"] = json!(true);
                t["state"] = json!("stoppedDL");
                t["completed"] = json!(500);
                t["progress"] = json!(0.01);
            }
            st["_upgrades"]["k"] = j;
            let mut reads = 0;
            with_env(&[("QB_STALL_SECONDS", "900")], || {
                with_http(
                    move |req| match req.url().path() {
                        "/api/v2/torrents/info" => {
                            reads += 1;
                            if reads == 2 && case == "seed" {
                                t["num_seeds"] = json!(1);
                            }
                            if reads == 2 && case == "byte" {
                                t["downloaded"] = json!(1);
                            }
                            if reads == 2 && case == "lost" {
                                return reply(json!([]));
                            }
                            reply(json!([t]))
                        }
                        "/api/v2/transfer/info" => reply(
                            json!({"connection_status":if case=="offline"{"disconnected"}else{"connected"}}),
                        ),
                        "/api/v2/torrents/stop" if case == "empty" => {
                            t["state"] = json!("stoppedDL");
                            reply(json!({}))
                        }
                        other => panic!("{case}: {other}"),
                    },
                    || run(app, &mut st, &item, "advance", "").unwrap(),
                )
            });
            if case == "late" {
                assert_eq!(st["_upgrades"]["k"]["progress"], 0.01);
                assert!(st["_upgrades"]["k"]["_parkedUntil"].is_number());
            } else {
                assert_eq!(st["_upgrades"]["k"].is_null(), case == "empty", "{case}");
            }
            assert_eq!(st["_quality"]["switch"]["k"].is_object(), case == "empty");
        }
    });
}

#[test]
fn selection_precedes_more_offers_and_starts_the_empty_watch_immediately() {
    with_media(|app, _, item| {
        let mut st = app.read();
        st["live"] = json!(true);
        st["_quality"]["later"]["next"] = json!(true);
        st["_quality"]["manual"]["next"] = json!("Next");
        st["_quality"]["retry"]["old"] = json!(now() - 90);
        st["_upgrades"]["old"] = json!({"at":now()-240,"speed":20000});
        let mut j = job(&item);
        j["_selectFeature"] = json!({"kind":"movie"});
        j["at"] = json!(now() - 180);
        st["_upgrades"]["k"] = j;
        app.quality_ready
            .lock()
            .unwrap()
            .insert("next".to_owned(), vec![json!({"until":now()+120})]);
        let planned = command(app, &mut st, &json!({"op":"plan","transfers":true})).unwrap();
        assert_eq!(planned["itemId"], "k");
        let mut t = task("upgrade-1", "stoppedDL");
        merge(
            &mut t,
            json!({"dlspeed":0,"progress":0.,"availability":0.,"num_seeds":0,"downloaded":0,"completed":0}),
        );
        with_env(&[("QB_STALL_SECONDS", "900")], || {
            with_http(
                move |req| match req.url().path() {
                    "/api/v2/torrents/info" => reply(json!([t])),
                    "/api/v2/torrents/files" => {
                        reply(json!([{"name":"Demo.2020.mkv","index":5,"priority":1,"size":100}]))
                    }
                    "/api/v2/torrents/start" => {
                        t["state"] = json!("stalledDL");
                        reply(json!({}))
                    }
                    "/api/v2/transfer/info" => reply(json!({"connection_status":"connected"})),
                    other => panic!("{other}"),
                },
                || run(app, &mut st, &item, "advance", "").unwrap(),
            )
        });
        assert_eq!(st["_upgrades"]["k"]["_watch"]["window"], 45);
        assert!(num(&st["_quality"]["retry"]["k"]) <= now() + 3);
        assert_eq!(
            command(app, &mut st, &json!({"op":"plan","transfers":true})).unwrap()["itemId"],
            "next"
        );
    });
}

#[test]
fn publishes_and_restores_verified_alternate_cuts_through_the_transfer_worker() {
    with_media(|app, root, mut item| {
        alternate_cuts(root);
        let path = root.join("movie/Demo.mkv");
        let old = root.join("original.mkv");
        fs::copy(&old, &path).unwrap();
        merge(
            &mut item,
            json!({"fingerprint":fingerprint(&path),"resumeCount":1,"resumePosition":750.,
                                "subtitleLanguage":"zh-CN","separateCut":false}),
        );
        let mut st = app.read();
        st["live"] = json!(true);
        st["_quality"]["remaining"] = json!(["k"]);
        app.commit(&st).unwrap();
        let size = fs::metadata(root.join("new.mkv")).unwrap().len();
        with_provider(json!([release(size)]), json!([]), || {
            let request = execute(app, &json!({"op":"advance","_movie":item})).unwrap();
            assert_eq!(request["waiting"], true, "{request}");
        });
        let tag = s(&app.read()["_upgrades"]["k"]["tag"]).to_string();
        let stage = root.join("stage").join(&tag);
        fs::create_dir(&stage).unwrap();
        fs::rename(root.join("new.mkv"), stage.join("Demo.2020.1080p.mkv")).unwrap();
        // Simulate the host observing a newer resume point while FFmpeg was staging.
        let changed = |state| {
            Acquisition::persistent(
                "".into(),
                Some(state),
                Box::new(|_, st| {
                    if st["_switching"].is_object() {
                        Err(crate::PROGRESS_CHANGED)
                    } else {
                        Ok(())
                    }
                }),
                |_| Ok(false),
                true,
            )
            .unwrap()
            .0
        };
        let busy = changed(app.read());
        with_provider(json!([]), json!([task(&tag, "stalledUP")]), || {
            assert_eq!(
                execute(&busy, &json!({"op":"advance","_movie":item})),
                Err(crate::PROGRESS_CHANGED)
            );
            assert!(!busy.stopping());
            assert_eq!(fs::read(&path).unwrap(), fs::read(&old).unwrap());
        });
        with_provider(json!([]), json!([task(&tag, "stalledUP")]), || {
            let result = execute(app, &json!({"op":"advance","_movie":item})).unwrap();
            assert_eq!(result, json!({"changed":true,"reason":"已升级"}));
        });
        let installed = app.read();
        assert_eq!(installed["_revisions"]["k"][0]["mapped"], true);
        assert!(installed.get("_switching").is_none());
        assert_eq!(probe(&path).unwrap()["height"], 90);
        item["fingerprint"] = json!(fingerprint(&path));
        item["resumePosition"] = json!(30.);
        let restore = || json!({"op":"restore","_movie":item,"tag":tag});
        assert!(execute(app, &restore()).is_err());
        item["resumePosition"] = json!(820.);
        let busy = changed(app.read());
        assert_eq!(
            execute(&busy, &json!({"op":"restore","_movie":item,"tag":tag})),
            Err(crate::PROGRESS_CHANGED)
        );
        assert!(!busy.stopping());
        assert_eq!(
            execute(app, &json!({"op":"restore","_movie":item,"tag":tag})).unwrap()["changed"],
            true
        );
        assert_eq!(fs::read(&path).unwrap(), fs::read(&old).unwrap());
        assert!(app.read().get("_switching").is_none());
    });
}

#[test]
fn same_length_checks_include_the_scene_at_the_current_resume_point() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let path = root.join("old");
    let candidate = root.join("new");
    let needs =
        |duration, pos| subtitles::needs_mapping(&path, &candidate, duration, duration, pos);
    assert!(!needs(3., None));
    assert!(!subtitles::same_scene(&path, &candidate, 3., 1.));
    assert!(!subtitles::same_scene(&path, &candidate, 50., 60.));
    with_env(&[("TEST_MEDIA_PATH", root.to_str().unwrap())], || {
        tool(&root, "ffmpeg", "exit 1");
        assert!(needs(60., None));
        assert!(!subtitles::same_scene(&path, &candidate, 60., 20.));
        // Keep regular 10/50/90 percent probes identical but edit the resume scene.
        tool(
            &root,
            "ffmpeg",
            r#"case "$*" in
            *"-ss 18 "*"/new "*) /bin/dd if=/dev/zero bs=16000 count=1 ;;
            *) printf '%16000s' x ;;
        esac"#,
        );
        assert!(!needs(60., None));
        assert!(!needs(60., Some(0.)));
        assert!(!needs(60., Some(25.)));
        assert!(needs(60., Some(20.)));
    });
}

#[test]
fn recovers_a_failed_install_and_refuses_an_unrelated_revision_chain() {
    with_media(|app, root, item| {
        let mut st = app.read();
        let path = root.join("movie/Demo.mkv");
        let id = identity(&path).unwrap();
        record(&mut st, "k", &id, id.clone(), "untracked", None);
        st["_revisions"]["k"] = json!([{"current":[1,2,3,4]},{"original":[5,6,7,8]}]);
        record(&mut st, "k", &id, id.clone(), "unrelated", None);
        assert_eq!(st["_revisions"]["k"][0]["current"], json!([1, 2, 3, 4]));
        st["_quality"]["recent"] = json!([{"movieId":"k","state":"已保留原版"}]);
        assert_eq!(
            run(app, &mut st, &item, "status", "").unwrap()["reason"],
            "已保留原版"
        );
        st["live"] = json!(true);
        st["_quality"]["remaining"] = json!(["k"]);
        st["_switching"] = json!({"itemId":"k","path":path,"prior":id,"next":[0,1,2,3]});
        app.commit(&st).unwrap();
        let req = json!({"op":"advance","_movie":{"itemId":"k"}});
        assert!(execute(app, &req).is_err());
        assert!(app.read().get("_switching").is_none());
        assert!(!app.stopping());
        st["_switching"]["prior"] = json!([1, 2, 3, 4]);
        app.commit(&st).unwrap();
        assert!(execute(app, &req).is_err());
        assert!(app.stopping());
    });
}
