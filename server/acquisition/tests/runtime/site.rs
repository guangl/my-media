//! Loopback stand-ins for qBittorrent, Prowlarr and MyMedia metadata.
use axum::{
    Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, Method, Uri},
};
use reqwest::Url;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    net::TcpListener,
    sync::{Arc, Mutex, MutexGuard},
    thread::{self, JoinHandle},
};
use tokio::{net::TcpListener as AsyncListener, runtime::Builder, sync::oneshot};

pub fn stem(kind: &str) -> &'static str {
    match kind {
        "movie" => "Demo.Beacon.2026.1080p",
        "series" => "Demo.Orbit.S02E01.1080p",
        _ => panic!("unexpected media kind {kind}"),
    }
}

#[derive(Default)]
pub struct Index {
    pub tasks: BTreeMap<String, Value>,
    pub controls: Vec<String>,
    pub alternate_movie: bool,
    pub sample_size: u64,
}

pub struct Site {
    pub url: String,
    data: Arc<Mutex<Index>>,
    stop: oneshot::Sender<()>,
    server: JoinHandle<()>,
}

impl Site {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let data = Arc::new(Mutex::new(Index::default()));
        let state = Arc::clone(&data);
        let (stop, done) = oneshot::channel();
        let server = thread::spawn(move || {
            let rt = Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(async {
                let listener = AsyncListener::from_std(listener).unwrap();
                let router = Router::new().fallback(handle).with_state(state);
                axum::serve(listener, router)
                    .with_graceful_shutdown(async {
                        let _ = done.await;
                    })
                    .await
                    .unwrap();
            });
        });
        Self {
            url,
            data,
            stop,
            server,
        }
    }

    pub fn index(&self) -> MutexGuard<'_, Index> {
        self.data.lock().unwrap()
    }

    pub fn finish(self) {
        self.stop.send(()).unwrap();
        self.server.join().unwrap();
        // A failed assertion in any handler poisons this lock.
        assert!(!self.data.is_poisoned());
    }
}

fn form(raw: &str) -> BTreeMap<String, String> {
    let mut url = Url::parse("http://127.0.0.1/").unwrap();
    url.set_query(Some(raw));
    let mut fields = BTreeMap::new();
    for (key, value) in url.query_pairs() {
        assert!(
            fields
                .insert(key.into_owned(), value.into_owned())
                .is_none()
        );
    }
    fields
}

impl Index {
    fn add(&mut self, body: &BTreeMap<String, String>) {
        let tag = &body["tags"];
        let digest = &body["urls"].split_once("btih:").unwrap().1[..40];
        assert!(["a", "b", "d"].iter().any(|c| digest == c.repeat(40)));
        assert_eq!(body["savepath"], format!("/stage/{tag}"));
        assert_eq!(body["stopCondition"], "MetadataReceived");
        let stopped = body["stopped"] == "true";
        assert_eq!(
            stopped,
            digest == "d".repeat(40),
            "only the alternate source is offered stopped"
        );
        let task = json!({
            "tags":tag,"save_path":body["savepath"],"hash":digest,"progress":0,
            "state":"stoppedDL"
        });
        assert!(self.tasks.insert(tag.clone(), task).is_none());
    }

    fn control(&mut self, action: &str, body: &BTreeMap<String, String>) {
        assert_eq!(body["deleteFiles"], "false");
        if action == "delete" {
            let before = self.tasks.len();
            self.tasks.retain(|_, t| t["hash"] != body["hashes"]);
            assert_eq!(before, self.tasks.len() + 1);
            return;
        }
        let mut matched = self
            .tasks
            .values_mut()
            .filter(|task| task["hash"] == body["hashes"]);
        let task = matched.next().unwrap();
        assert!(matched.next().is_none());
        task["state"] = json!(match action {
            "stop" => "stoppedDL",
            "start" => "downloading",
            _ => panic!("unexpected qB action {action}"),
        });
        self.controls.push(action.to_owned());
    }

    fn search(&self, query: &str) -> Value {
        let params = form(query);
        assert_eq!(params["indexerIds"], "1");
        let (kind, hashes): (&str, &[&str]) = match params["categories"].as_str() {
            "2000" if self.alternate_movie => ("movie", &["a", "d"]),
            "2000" => ("movie", &["e", "a"]),
            "5000" => ("series", &["b"]),
            category => panic!("unexpected category {category}"),
        };
        Value::Array(hashes.iter().map(|hash|json!({
            "indexerId":1,"title":if *hash == "e" { "Demo.Beacon.2026.720p.CHS" } else { stem(kind) },"protocol":"torrent","infoHash":hash.repeat(40),"seeders":4
        })).collect())
    }
}

fn metadata(path: &str, body: &[u8]) -> Value {
    let input: Value = serde_json::from_slice(body).unwrap();
    if path == "/mymedia.metadata.v1.MetadataService/Search" {
        let (id, title, original, year) = match input["kind"].as_str().unwrap() {
            "movie" => ("701", "灯塔", "Demo Beacon", 2026),
            "series" => ("702", "试播剧", "Demo Orbit", 2025),
            kind => panic!("unexpected metadata kind {kind}"),
        };
        return json!({"candidates":[{"provider":"tmdb","id":id,"title":title,"original_title":original,"year":year}],"notes":[]});
    }
    assert_eq!(path, "/mymedia.metadata.v1.MetadataService/Subscription");
    let input: Value = serde_json::from_str(input["queryJson"].as_str().unwrap()).unwrap();
    if input["op"] == "bangumi_search" {
        assert_eq!(input["query"], "Demo Beacon");
        return json!({"list":[]});
    }
    assert_eq!(input["op"], "tmdb_season");
    let seasons = (0..=2)
        .map(|n| json!({"season_number":n,"id":n+1,"episode_count":1}))
        .collect::<Vec<_>>();
    json!({"id":702,"status":"Ended","seasons":seasons,"season/2":{
        "id":3,"season_number":2,"episodes":[{"show_id":702,"episode_number":1,"season_number":2,"air_date":"2000-01-01"}]
    }})
}

async fn handle(
    State(shared): State<Arc<Mutex<Index>>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> String {
    let mut site = shared.lock().unwrap();
    let data = match (method, uri.path()) {
        (Method::GET, "/api/v2/app/version") => return "v5.3.0".into(),
        (Method::GET, "/api/v2/transfer/info") => json!({"connection_status":"connected"}),
        (Method::GET, "/api/v2/torrents/info") => {
            Value::Array(site.tasks.values().cloned().collect())
        }
        (Method::GET, "/api/v2/torrents/files") => {
            let hash = &form(uri.query().unwrap())["hash"];
            let name = stem(if *hash == "b".repeat(40) {
                "series"
            } else {
                "movie"
            });
            json!([
                {"name":format!("release/{name}.mkv"),"index":2,"priority":1,"size":site.sample_size},
                {"name":format!("release/{name}.chs.srt"),"index":4,"priority":1,"size":super::CAPTION.len()}
            ])
        }
        (Method::GET, path) => {
            assert_eq!(headers["X-Api-Key"], "public-only");
            match path {
                "/api/v1/indexer" => json!([
                    {"id":1,"enable":true,"privacy":"public","protocol":"torrent"},
                    {"id":2,"enable":true,"privacy":"private","protocol":"torrent"}
                ]),
                "/api/v1/search" => site.search(uri.query().unwrap()),
                _ => panic!("unexpected index route {path}"),
            }
        }
        (Method::POST, path) if path.starts_with("/api/v2/torrents/") => {
            let params = form(std::str::from_utf8(&body).unwrap());
            match path.strip_prefix("/api/v2/torrents/").unwrap() {
                "add" => site.add(&params),
                action => site.control(action, &params),
            }
            return "Ok.".into();
        }
        (Method::POST, path) => {
            assert_eq!(headers["Authorization"], "Bearer fixture-metadata");
            assert_eq!(headers["connect-protocol-version"], "1");
            json!({"resultJson":metadata(path,&body).to_string()})
        }
        (method, path) => panic!("unexpected route {method} {path}"),
    };
    data.to_string()
}
