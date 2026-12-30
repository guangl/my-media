use super::{CACHE, Identity, NETWORK, Results, cache_slot, local, lookup, public_query};
use crate::media::segments::Entry;
use serde_json::json;
use std::{
    env, fs,
    os::unix::fs::symlink,
    process::Command,
    thread,
    time::{Duration, Instant},
};
use tempfile::tempdir;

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
async fn local_ordering_and_sidecars_do_not_leak_paths_across_libraries() {
    const CHILD: &str = "MYMEDIA_SEGMENT_LOOKUP_TEST";
    let Some(folder) = env::var_os(CHILD) else {
        let tmp = tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        fs::create_dir(base.join("data")).unwrap();
        fs::create_dir(base.join("media")).unwrap();
        assert!(
            Command::new(env::current_exe().unwrap())
                .args(["--exact", thread::current().name().unwrap()])
                .env(CHILD, &base)
                .env("MYMEDIA_DATA_DIR", base.join("data"))
                .env("MYMEDIA_MEDIA_ROOT", base.join("media"))
                .env("MYMEDIA_COMMUNITY_SKIPS", "1")
                .env_remove("MYMEDIA_METADATA_URL")
                .status()
                .unwrap()
                .success()
        );
        return;
    };
    let base = std::path::PathBuf::from(folder);
    let root = base.join("media");
    let season = root.join("Show/S01");
    fs::create_dir_all(&season).unwrap();
    let mut entry: Entry = serde_json::from_value(json!({
        "id":"show","revision":1,"version":"v","season":"1","episode":"2",
        "root":root,"path":season.join("episode.mkv"),"duration":1420,
        "series":"Show","generation":0,"opening":"first","ending":"first","detected":{}
    }))
    .unwrap();
    let outside = base.join("tvshow.nfo");
    fs::write(&outside, "<tvshow><tmdbid>777</tmdbid></tvshow>").unwrap();
    symlink(&outside, season.join("tvshow.nfo")).unwrap();
    assert!(public_query(&entry, 1, 2).await.tmdb.is_empty());
    fs::write(
        root.join("Show/tvshow.nfo"),
        "<tvshow><tmdbid>313346</tmdbid></tvshow>",
    )
    .unwrap();
    let query = public_query(&entry, 1, 2).await;
    assert_eq!(query.tmdb, "313346");
    assert_eq!((query.season, query.episode), (1, 2));
    let rejected = local(Identity {
        root: base.join("data").to_string_lossy().into_owned(),
        path: entry.identity.path.clone(),
        ..Default::default()
    });
    assert!(rejected.path.is_empty() && rejected.tmdb.is_empty());
    for number in ["x", "0"] {
        entry.episode = number.into();
        lookup(&entry).await;
    }
    assert!(CACHE.lock().unwrap().is_empty());
    entry.episode = "2".into();
    let permits = NETWORK.acquire_many(4).await.unwrap();
    lookup(&entry).await;
    assert!(cache_slot(&entry, 1, 2).lock().await.is_none());
    drop(permits);
    let until = Instant::now() + Duration::from_secs(60);
    for episode in 1..=1024 {
        *cache_slot(&entry, 1, episode).lock().await = Some((until, Results::default()));
    }
    let _slot = cache_slot(&entry, 1, 1025);
    assert_eq!(CACHE.lock().unwrap().len(), 1024);
}
