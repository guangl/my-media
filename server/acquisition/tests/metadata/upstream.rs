//! Loopback-only provider and downloader endpoints for the real metadata server.
use super::TOKEN;
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use reqwest::Url;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
};
use tokio::{
    net::TcpListener,
    runtime::{Builder, Runtime},
};

#[derive(Default)]
struct Log {
    paths: Vec<String>,
    leaked_token: bool,
    unknown: Vec<String>,
}

type Calls = Arc<Mutex<Log>>;

pub(super) struct Upstream {
    pub address: SocketAddr,
    calls: Calls,
    _runtime: Runtime,
}

impl Upstream {
    pub fn start() -> Self {
        let calls = Calls::default();
        let router = Router::new()
            .route(
                "/mymedia.metadata.v1.MetadataService/Search",
                post(redirect_search),
            )
            .fallback(get(provider))
            .with_state(calls.clone());
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let address = runtime.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
            address
        });
        Self {
            address,
            calls,
            _runtime: runtime,
        }
    }
    pub fn count(&self) -> usize {
        self.calls.lock().unwrap().paths.len()
    }
    pub fn verify(&self, paths: &[&str]) {
        let log = self.calls.lock().unwrap();
        assert!(!log.leaked_token, "internal credentials reached a provider");
        assert!(
            log.unknown.is_empty(),
            "unexpected provider requests: {:?}",
            log.unknown
        );
        for path in paths {
            assert!(
                log.paths.iter().any(|p| p == path),
                "missing {path} in {:?}",
                log.paths
            );
        }
    }
}

async fn redirect_search(
    State(calls): State<Calls>,
    uri: Uri,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let mut log = calls.lock().unwrap();
    log.paths.push(uri.path().into());
    if uri.query().is_some()
        || headers
            .get(header::AUTHORIZATION)
            .is_none_or(|v| v != format!("Bearer {TOKEN}").as_str())
        || headers
            .values()
            .any(|v| v.to_str().is_ok_and(|v| v.contains("other-secret")))
        || body != json!({"kind":"movie","provider":"tmdb","query":"Orbit","language":"zh-CN"})
    {
        log.unknown.push("unexpected metadata request".into());
    }
    (StatusCode::FOUND, [(header::LOCATION, "/forbidden")]).into_response()
}

fn claim(value: Value) -> Value {
    json!([{"mainsnak":{"datavalue":{"value":value}}}])
}

async fn provider(State(calls): State<Calls>, uri: Uri, headers: HeaderMap) -> Response {
    let mut log = calls.lock().unwrap();
    let path = uri.path();
    log.paths.push(path.to_owned());
    log.leaked_token |= uri.to_string().contains(TOKEN)
        || headers
            .values()
            .any(|h| h.to_str().is_ok_and(|v| v.contains(TOKEN)));
    let url = Url::parse(&format!("http://localhost{uri}")).unwrap();
    let params = url.query_pairs().collect::<BTreeMap<_, _>>();
    let param = |key: &str| params.get(key).map(|x| x.as_ref()).unwrap_or("");
    let show = json!({"id":21,"name":"Orbit","premiered":"2020-01-01","externals":{"imdb":"tt1234567"},"_embedded":{"seasons":[{"id":2,"number":1}]}});
    let anime = json!({"type":2,"id":37,"name":"Orbit","name_cn":"星","eps_count":12});
    let value = match path {
        "/TVmaze/search/shows" | "/tvmaze/search/shows" if param("q") == "星" => json!([]),
        "/TVmaze/search/shows" | "/tvmaze/search/shows" if param("q") == "Orbit" => {
            json!([{"show":show}])
        }
        "/wikidata/w/api.php" if param("action") == "query" => {
            json!({"query":{"search":[{"title":"Q8"}]}})
        }
        "/wikidata/w/api.php" if param("action") == "wbgetentities" && param("ids") == "Q8" => {
            json!({
                "entities":{"Q8":{"id":"Q8","labels":{"zh":{"value":"星"}},"claims":{
                    "P31":claim(json!({"id":"Q5398426"})),
                    "P345":claim(json!("tt1234567"))
                }}}
            })
        }
        "/Wikidata/w/api.php" => json!({"query":{"search":[{"title":"Q9"}]}}),
        "/Wikidata/wiki/Special:EntityData/Q9.json" => json!({
            "entities":{"Q9":{"id":"Q9","labels":{"zh":{"value":"星"},"en":{"value":"Orbit"}},
                "claims":{"P31":claim(json!({"id":"Q11424"}))}}}
        }),
        "/tvmaze/lookup/shows" if param("imdb") == "tt1234567" => {
            return (
                StatusCode::MOVED_PERMANENTLY,
                [(header::LOCATION, "https://api.tvmaze.com/shows/21")],
            )
                .into_response();
        }
        "/tvmaze/shows/21" => show,
        "/tvmaze/shows/12" => json!({"id":12}),
        "/tvmaze/seasons/2/episodes" => json!([]),
        "/tvmaze/search/people" if param("q") == "Alex" => {
            json!([{"person":{"id":7,"name":"Alex"}}])
        }
        "/tvmaze/people/7/castcredits" if param("embed") == "show" => json!([]),
        "/tvmaze/people/7/guestcastcredits" if param("embed") == "episode" => json!([]),
        "/TMDB/3/search/movie" => json!({"results":[
            {"id":42,"title":"星","original_title":"Orbit","release_date":"2021-09-12"},
            {"id":43,"title":"Private","adult":true}
        ]}),
        "/tmdb/search/person" if param("query") == "Alex" => {
            json!({"results":[{"id":9,"name":"Alex"}]})
        }
        "/tmdb/person/9" if param("append_to_response") == "movie_credits" => {
            json!({"id":9,"movie_credits":{"cast":[]}})
        }
        "/tmdb/tv/22" => json!({"id":22,"seasons":[{"id":4,"season_number":1}]}),
        "/tmdb/tv/22/season/1" => json!({"id":4,"season_number":1,"episodes":[]}),
        "/bangumi/subjects/37" => json!({"id":37,"eps":12}),
        "/bangumi/v0/episodes" if param("subject_id") == "37" => {
            json!({"data":[{"sort":1,"airdate":"2020-01-01"}]})
        }
        "/bangumi/v0/subjects/37/subjects" => json!([{"id":38,"relation":"续集","type":2}]),
        "/bangumi/subjects/38" => json!({"id":38,"platform":"TV"}),
        "/bangumi/calendar" => json!([{"items":[anime]}]),
        "/bangumi/search/subject/Orbit" => json!({"list":[anime]}),
        "/api/v2/app/version" => return "v5.1.0".into_response(),
        // A second scheduler pass must not try the newly created show's public RSS.
        "/api/v2/torrents/info" if log.paths.iter().any(|s| s == "/bangumi/subjects/38") => {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        "/api/v2/torrents/info" => json!([]),
        _ => {
            log.unknown.push(uri.to_string());
            return StatusCode::NOT_FOUND.into_response();
        }
    };
    Json(value).into_response()
}
