use super::{
    host::Library,
    thumbnail::Artwork,
    translation::{cached_names, library_enabled},
};
use crate::{infrastructure::db, library::prefetch::Work};
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use metadata_providers::refresh::{
    Host, Job, Sidecar,
    workflow::{Image, Images},
};
use serde_json::json;
use std::{env, os::unix::fs::symlink};
use tokio::fs;
use uuid::Uuid;

#[test]
fn explicit_library_selection_can_restrict_or_disable_automation() {
    assert!(library_enabled("*", "a"));
    assert!(library_enabled("b, a", "a"));
    assert!(!library_enabled("b,c", "a"));
    assert!(!library_enabled("", "a"));
    assert!(!library_enabled("0", "a"));
}

#[tokio::test]
#[ignore = "requires a disposable mymedia_test database and a temporary MYMEDIA_DATA_DIR"]
async fn refresh_isolates_credit_history_and_rejects_unsafe_sidecars() {
    let url = env::var("MYMEDIA_TEST_DATABASE_URL").unwrap();
    assert!(url.rsplit('/').next().unwrap().starts_with("mymedia_test"));
    assert!(env::var_os("MYMEDIA_DATA_DIR").is_some());
    let pool = db::pool(url);
    let library = Uuid::new_v4().to_string();
    let mut conn = db::connection(&pool).await.unwrap();
    sql_query("WITH lib AS (
        INSERT INTO mymedia.library(id,name,kind,language,roots)
        VALUES ($1::uuid,$1::text,'movie','zh-CN',ARRAY['/test']) RETURNING id
    ), film AS (
        INSERT INTO mymedia.catalog_item(library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider,meta_actresses)
        SELECT id,'/test','/test/'||$1::text,'a','','','','','','','av','林叶' FROM lib RETURNING id
    ) INSERT INTO mymedia.catalog_translation(item_id,field,source_text,translated,target_language)
      SELECT id,'actresses','林はる','林叶','zh-CN' FROM film")
        .bind::<Text,_>(&library).execute(&mut *conn).await.unwrap();
    let work = Work {
        kind: "av".into(),
        automatic: true,
        provider: "av".into(),
        id: "AB-100".into(),
        season: 0,
        language: "zh-CN".into(),
        library: library.clone(),
        root: "/test".into(),
    };
    let original = json!({"actresses":"林はる"});
    let mut fields = original.clone();
    cached_names(&pool, &work, &mut fields).await;
    assert_eq!(fields["actresses"], "林叶");
    sql_query(
        "UPDATE mymedia.catalog_item SET locked=ARRAY['actresses'] WHERE library_id=$1::uuid",
    )
    .bind::<Text, _>(&library)
    .execute(&mut *conn)
    .await
    .unwrap();
    let mut fields = original.clone();
    cached_names(&pool, &work, &mut fields).await;
    assert_eq!(fields, original);
    let dir = db::data().join("config/credit-names");
    fs::create_dir_all(&dir).await.unwrap();
    fs::write(
        dir.join(format!("{library}.tsv")),
        "cast\t林晴\t林はる\thttps://example.org/person",
    )
    .await
    .unwrap();
    cached_names(&pool, &work, &mut fields).await;
    assert_eq!(fields["actresses"], "林晴");
    let host = Library {
        pool: &pool,
        claim: &library,
    };
    assert!(host.air_dates("zh-CN", 999, 1).await.unwrap().is_empty());
    let root = db::data().join(&library);
    fs::create_dir_all(&root).await.unwrap();
    let mut job = Job::new("movie", "Film", "zh-CN");
    job.library_id = library.clone();
    job.root = root.display().to_string();
    job.path = root.join("film.m3u8").display().to_string();
    let nfo = root.join("film.nfo");
    symlink(dir.join(format!("{library}.tsv")), &nfo).unwrap();
    assert!(matches!(host.sidecar(&job.path).await, Sidecar::Missing));
    fs::remove_file(&nfo).await.unwrap();
    fs::write(&nfo, [0xff]).await.unwrap();
    assert!(matches!(host.sidecar(&job.path).await, Sidecar::Unreadable));
    fs::write(&nfo, vec![b'a'; 524289]).await.unwrap();
    assert!(matches!(host.sidecar(&job.path).await, Sidecar::Unreadable));
    fs::write(&nfo, "<movie/>").await.unwrap();
    assert!(matches!(host.sidecar(&job.path).await, Sidecar::Xml(xml) if xml=="<movie/>"));
    let images = Artwork {
        id: &library,
        claim: &library,
    };
    for kind in [Image::Poster, Image::Still, Image::Backdrop, Image::Logo] {
        assert!(images.local(&job, kind).await.is_none());
    }
    let old = "/images/catalog/old.webp";
    assert_eq!(images.frame(&job, old).await, old);
    let remote = "https://art.example.invalid/frame";
    assert!(host.import_cover(remote).await.is_none());
    assert!(images.remote(remote).await.is_none());
}
