use super::{Identity, get};
use axum::{Router, extract::Query, http::StatusCode, routing::get as route};
use serde_json::json;
use std::collections::HashMap;
use tokio::net::TcpListener;

#[test]
fn folder_ids_respect_library_boundaries_and_existing_matches() {
    let mut ids = Identity {
        root: "/media/[tmdb-123]/Shows".into(),
        path: "/media/[tmdb-123]/Shows/Series {IMDBid=tt1234567} [tvdb-99]/S01/episode.mkv".into(),
        tvdb: "44".into(),
        ..Default::default()
    };
    ids.folder_tags();
    assert_eq!(ids.imdb, "tt1234567");
    assert_eq!(ids.tvdb, "44");
    ids.path = "/media/[tmdb-123]/Shows/episode.mkv".into();
    ids.folder_tags();
    for xml in [
        "<tvshow>",
        "<movie><tmdbid>13</tmdbid></movie>",
        "<tvshow><tvdbid>45</tvdbid><tmdbid>12</tmdbid></tvshow>",
    ] {
        ids.nfo(xml);
        assert!(ids.tmdb.is_empty());
    }
}

#[tokio::test]
async fn community_response_limit_includes_json_whitespace() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let app = Router::new().route(
        "/",
        route(|Query(args): Query<HashMap<String, String>>| async move {
            match args["episode"].as_str() {
                "1" => Ok("{}".to_owned() + &" ".repeat(65534)),
                "2" => Ok("{}".to_owned() + &" ".repeat(65535)),
                "3" => Ok("invalid".to_owned()),
                _ => Err(StatusCode::NOT_FOUND),
            }
        }),
    );
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    assert_eq!(get(&url, &[("episode", "1")]).await, Some(json!({})));
    for episode in ["2", "3", "4"] {
        assert!(get(&url, &[("episode", episode)]).await.is_none());
    }
    task.abort();
}
