use super::{EntityCache, MediaKind, MediaProvider, Tmdb, bangumi::Bangumi, collect, search};
use axum::{Router, http::StatusCode};
use reqwest::{Client, Proxy};
use tokio::net::TcpListener;

#[tokio::test]
async fn reports_provider_failures_without_unrelated_fallback_matches() {
    // Reject all upstream connections locally, including HTTPS CONNECT.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = Proxy::all(format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let client = Client::builder().proxy(proxy).build().unwrap();
    let app = Router::new().fallback(|| async { StatusCode::BAD_GATEWAY });
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let cache = EntityCache::default();
    let bgm = Bangumi::default();
    let tmdb = Tmdb::new("fixture").unwrap();
    for (query, selected, note) in [
        ("tmdb:invalid", None, "TMDB ID 无效"),
        ("tmdb:1", None, "配置 TMDB"),
        ("bangumi:0", None, "Bangumi ID 无效"),
        ("bangumi:12", None, "Bangumi："),
        ("Film", Some(MediaProvider::Tmdb), "配置 TMDB"),
        ("Film", Some(MediaProvider::Tvmaze), "只支持剧集"),
    ] {
        let result = search(
            &client,
            &cache,
            (None, &bgm),
            MediaKind::Movie,
            query,
            "zh-CN",
            selected,
        )
        .await;
        assert!(result.candidates.is_empty());
        assert_eq!(result.notes.len(), 1);
        assert!(result.notes[0].contains(note), "{:?}", result.notes);
    }
    let providers = (Some(&tmdb), &bgm);
    let all = search(
        &client,
        &cache,
        providers,
        MediaKind::Series,
        "Series",
        "zh-CN",
        None,
    )
    .await;
    assert!(all.candidates.is_empty());
    for name in ["Wikidata", "TVmaze", "TMDB", "Bangumi"] {
        assert!(
            all.notes.iter().any(|note| note.starts_with(name)),
            "{:?}",
            all.notes
        );
    }
    let sources = collect(
        &client,
        &cache,
        providers,
        MediaKind::Series,
        MediaProvider::Bangumi,
        "12",
        "zh-CN",
    )
    .await
    .unwrap();
    assert_eq!(sources.len(), 1);
    assert!(sources[0].fields.is_empty());
    task.abort();
}
