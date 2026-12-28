//! Run with MYMEDIA_TEST_METADATA_BIN pointing at the debug metadata binary.
//! Debug mode routes provider traffic to the local fixture via MYMEDIA_FIXTURE_PORT.
use crate::{support::Service, upstream::Upstream};
use reqwest::{blocking::Client, redirect::Policy};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{BufRead, BufReader},
    net::SocketAddr,
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tempfile::tempdir;

mod support;
#[path = "metadata/upstream.rs"]
mod upstream;

const TOKEN: &str = "internal-only";

struct Metadata {
    process: Child,
    url: String,
    upstream: Upstream,
}

impl Metadata {
    fn start() -> Self {
        let binary = env::var_os("MYMEDIA_TEST_METADATA_BIN")
            .expect("set MYMEDIA_TEST_METADATA_BIN to the debug metadata binary");
        let upstream = Upstream::start();
        let process = Command::new(binary)
            .env_clear()
            .env("MYMEDIA_BIND", "127.0.0.1:0")
            .env("MYMEDIA_METADATA_TOKEN", TOKEN)
            .env("MYMEDIA_FIXTURE_PORT", upstream.address.port().to_string())
            .env("MYMEDIA_TMDB_API_KEY", "fixture")
            .env("NO_PROXY", "127.0.0.1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut metadata = Self {
            process,
            url: String::new(),
            upstream,
        };
        let stderr = metadata.process.stderr.take().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut lines = BufReader::new(stderr).lines();
            let _ = tx.send(lines.next());
            for line in lines.map_while(Result::ok) {
                eprintln!("{line}");
            }
        });
        let line = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("metadata startup timed out")
            .expect("metadata exited before binding")
            .unwrap();
        let address: SocketAddr = line
            .strip_prefix("元数据服务正在监听 ")
            .unwrap_or_else(|| panic!("metadata startup: {line}"))
            .parse()
            .unwrap();
        assert!(address.ip().is_loopback() && address.port() != 0);
        metadata.url = format!("http://{address}");
        metadata
    }

    fn config(&self, dir: &Path) -> BTreeMap<String, String> {
        BTreeMap::from([
            (
                "STATE".into(),
                dir.join("state.json").to_str().unwrap().into(),
            ),
            ("TOKEN".into(), "test-subscriptions-only".into()),
            ("PREVIEW".into(), "1".into()),
            ("MYMEDIA_METADATA_URL".into(), self.url.clone()),
            ("MYMEDIA_METADATA_TOKEN".into(), TOKEN.into()),
        ])
    }

    fn client(&self) -> Client {
        Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap()
    }
}

impl Drop for Metadata {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn verify_actor(service: &Service, kind: &str, reference: &str) {
    let hits = service.post(
        "people",
        json!({"op":"search","kind":kind,"role":"actor","q":"Alex"}),
    );
    assert_eq!(hits[0]["ref"], reference);
    assert_eq!(hits[0]["name"], "Alex");
    assert_eq!(
        service.post(
            "people",
            json!({"op":"works","kind":kind,"role":"actor","ref":reference})
        ),
        json!([])
    );
}

#[test]
#[ignore = "requires MYMEDIA_TEST_METADATA_BIN"]
fn public_catalogues_resolve_chinese_aliases_and_save_verified_seasons() {
    let metadata = Metadata::start();
    let dir = tempdir().unwrap();
    let service = Service::start(&metadata.config(dir.path()));
    let shows = service.post("discover", json!({"kind":"series","q":"Orbit","season":2}));
    assert_eq!(shows.as_array().unwrap().len(), 1);
    let show = &shows[0];
    assert_eq!(show["ref"], "tvmaze:21");
    assert_eq!(show["season"], 2);
    let alias = service.post("discover", json!({"kind":"series","q":"星"}));
    assert_eq!(alias[0]["ref"], show["ref"]);
    assert_eq!(alias[0]["title"], "星");
    let film = service.post("discover", json!({"kind":"movie","q":"星"}));
    assert_eq!(film[0]["ref"], "wikidata:Q9");
    assert_eq!(film[0]["originalTitle"], "Orbit");
    assert_eq!(
        service.post("seasons", json!({"ref":show["ref"]})),
        json!({"seasons":[1]})
    );
    for reference in ["tvmaze:0", "tvmaze:12"] {
        service.expect("seasons", json!({"ref":reference}), 400);
    }
    service.expect("saveSeasons", json!({"show":film[0]}), 400);
    service.expect("saveSeasons", json!({"show":show,"seasons":[1,2]}), 400);
    service.post("save", json!({"show":film[0]}));
    for added in [1, 0] {
        assert_eq!(
            service.post("saveSeasons", json!({"show":alias[0],"seasons":[1]})),
            json!({"ok":true,"added":added})
        );
    }
    let state = service.post("state", json!({}));
    assert_eq!(state["shows"].as_object().unwrap().len(), 2);
    assert_eq!(
        service.post("preview", json!({"show":alias[0]})),
        json!({"rows":[],"errors":[],"have":[]})
    );
    verify_actor(&service, "series", "tvmaze:7");
    metadata.upstream.verify(&[
        "/tvmaze/lookup/shows",
        "/tvmaze/shows/21",
        "/tvmaze/seasons/2/episodes",
        "/tvmaze/people/7/castcredits",
        "/tvmaze/people/7/guestcastcredits",
        "/wikidata/w/api.php",
        "/Wikidata/wiki/Special:EntityData/Q9.json",
    ]);
}

#[test]
#[ignore = "requires MYMEDIA_TEST_METADATA_BIN"]
fn central_tmdb_filters_adult_movies_and_rejects_invalid_tokens_before_lookup() {
    let metadata = Metadata::start();
    let dir = tempdir().unwrap();
    let mut vars = metadata.config(dir.path());
    vars.insert("MYMEDIA_METADATA_TMDB".into(), "1".into());
    let search = json!({"kind":"movie","q":"Orbit"});
    {
        let service = Service::start(&vars);
        let films = service.post("discover", search.clone());
        assert_eq!(films.as_array().unwrap().len(), 1);
        assert_eq!(films[0]["ref"], "tmdb:42");
        assert_eq!(films[0]["year"], 2021);
        assert_eq!(films[0]["originalTitle"], "Orbit");
        verify_actor(&service, "movie", "tmdb:9");
        let show = json!({"kind":"series","title":"Orbit","ref":"tmdb:22","season":1});
        assert_eq!(
            service.post("preview", json!({"show":show})),
            json!({"rows":[],"errors":[],"have":[]})
        );
    }
    metadata.upstream.verify(&[
        "/TMDB/3/search/movie",
        "/tmdb/person/9",
        "/tmdb/tv/22/season/1",
    ]);
    let before = metadata.upstream.count();
    let denied = metadata
        .client()
        .post(format!(
            "{}/mymedia.metadata.v1.MetadataService/Search",
            metadata.url
        ))
        .header("connect-protocol-version", "1")
        .bearer_auth("wrong")
        .json(&json!({"kind":"movie","query":"Orbit","provider":"tmdb","language":"zh-CN"}))
        .send()
        .unwrap();
    assert_eq!(denied.status(), 401);
    for token in ["wrong", ""] {
        vars.insert("MYMEDIA_METADATA_TOKEN".into(), token.into());
        Service::start(&vars).expect("discover", search.clone(), 400);
    }
    assert_eq!(metadata.upstream.count(), before);
}

#[test]
#[ignore = "requires MYMEDIA_TEST_METADATA_BIN"]
fn bangumi_calendar_and_scheduler_renew_the_next_tv_season() {
    let metadata = Metadata::start();
    // The public anime discovery command tries AniBT before Bangumi. Query the
    // local metadata endpoints here to keep this test independent of public DNS.
    let client = metadata.client();
    let query = |body: Value| {
        let result = client
            .post(format!(
                "{}/mymedia.metadata.v1.MetadataService/Subscription",
                metadata.url
            ))
            .bearer_auth(TOKEN)
            .header("connect-protocol-version", "1")
            .json(&json!({"queryJson":body.to_string()}))
            .send()
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .unwrap();
        serde_json::from_str::<Value>(result["resultJson"].as_str().unwrap()).unwrap()
    };
    let result = query(json!({"op":"bangumi_search","query":"Orbit"}));
    assert_eq!(result["list"][0]["id"], 37);
    let calendar = query(json!({"op":"bangumi_calendar"}));
    assert_eq!(calendar[0]["items"][0]["eps_count"], 12);
    let dir = tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let mut vars = metadata.config(&base);
    vars.insert("PREVIEW".into(), "0".into());
    vars.insert("MIN_GIB".into(), "0".into());
    vars.insert(
        "QB_URL".into(),
        format!("http://{}", metadata.upstream.address),
    );
    for name in ["LIBRARY", "STAGE"] {
        let mount = base.join(name);
        fs::create_dir(&mount).unwrap();
        fs::write(mount.join(".media-subscriptions-root"), "").unwrap();
        vars.insert(name.into(), mount.to_str().unwrap().into());
    }
    let service = Service::start(&vars);
    // The personal feed has no local credentials, so this exercises the real
    // metadata and renewal cycle without retrieving releases or submitting jobs.
    let show = json!({"kind":"anime","title":"Orbit","bgm":37,"renew":true,
        "feeds":[{"url":"https://anibt.net/rss/subscriptions.xml"}]});
    service.post("import", json!({"rows":[show]}));
    service.post("start", json!({"stopped":true}));
    let deadline = Instant::now() + Duration::from_secs(8);
    let state = loop {
        let state = service.post("state", json!({}));
        if state["shows"].as_object().unwrap().len() == 2 {
            break state;
        }
        assert!(Instant::now() < deadline, "renewal timed out: {state}");
        thread::sleep(Duration::from_millis(25));
    };
    service.post("pause", json!({}));
    let shows = state["shows"].as_object().unwrap();
    let (key, first) = shows.iter().find(|(_, s)| s["bgm"] == 37).unwrap();
    assert_eq!(first["season"], 1);
    assert_eq!(first["total"], 12);
    assert_eq!(state["status"][key]["aired"], json!([1]));
    let sequel = shows.values().find(|s| s["bgm"] == 38).unwrap();
    assert_eq!(sequel["season"], 2);
    assert_eq!(sequel["renew"], false);
    assert_eq!(state["jobs"], json!({}));
    metadata.upstream.verify(&[
        "/bangumi/calendar",
        "/bangumi/search/subject/Orbit",
        "/bangumi/subjects/37",
        "/bangumi/v0/episodes",
        "/bangumi/v0/subjects/37/subjects",
        "/bangumi/subjects/38",
    ]);
}

#[test]
fn subscription_search_sends_only_internal_credentials_and_stops_at_redirects() {
    let dir = tempdir().unwrap();
    let upstream = Upstream::start();
    let vars = BTreeMap::from([
        (
            "STATE".into(),
            dir.path().join("state.json").to_str().unwrap().into(),
        ),
        ("TOKEN".into(), "test-subscriptions-only".into()),
        ("PREVIEW".into(), "1".into()),
        ("TMDB_API_KEY".into(), "other-secret".into()),
        (
            "MYMEDIA_METADATA_URL".into(),
            format!("http://{}/", upstream.address),
        ),
        ("MYMEDIA_METADATA_TOKEN".into(), TOKEN.into()),
    ]);
    let service = Service::start(&vars);
    service.expect("discover", json!({"kind":"movie","q":"Orbit"}), 400);
    assert_eq!(upstream.count(), 1);
    upstream.verify(&["/mymedia.metadata.v1.MetadataService/Search"]);
}
